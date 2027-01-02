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
  if (/停止|dihentikan/i.test(text)) return "MH-STOP-01";
  if (/登录|Cookie|auth|unauthor|sesi/i.test(text)) return "MH-SESI-01";
  if (/超时|timeout|timed out|等待/i.test(text)) return "MH-TIMEOUT-01";
  if (/暂未|未收到|未生成|同步|parse|解析/i.test(text)) return "MH-BALAS-01";
  if (hasContent) return "MH-PARSIAL-01";
  return "MH-KIRIM-01";
}

export function errorText(code: string): string {
  switch (code) {
    case "MH-STOP-01": return "Dihentikan olehmu.";
    case "MH-SESI-01": return "Sesi akun berakhir. Masuk lagi untuk melanjutkan.";
    case "MH-TIMEOUT-01": return "Balasan belum diterima sampai batas waktu. Ketuk Coba lagi untuk menyinkronkan.";
    case "MH-BALAS-01": return "Balasan belum bisa dibaca. Ketuk Coba lagi untuk menyinkronkan.";
    case "MH-PARSIAL-01": return "Balasan baru sebagian. Ketuk Coba lagi untuk menyinkronkan sisanya.";
    case "MH-KIRIM-01": return "Pesan belum terkirim. Periksa koneksi lalu coba lagi.";
    default: return "Terjadi kesalahan. Coba lagi.";
  }
}

// Label kode kuota + status HTTP persis dari backend, mis.
// "MH-KUOTA-05 HTTP 404". Null bila tidak ada kode kuota.
export function quotaErrorLabel(raw: unknown): string | null {
  const text = String(raw ?? "");
  const m = text.match(/MH-KUOTA-\d+(?: HTTP \d{3})?/);
  if (!m) return null;
  // 0.9.42: alasan server aman dari backend (sudah disanitasi,
  // tanpa cookie/token/HTML) ikut tampil agar 500 bisa didiagnosis.
  const reason = text.match(/alasan server: ([^\n]{1,160})/)?.[1]
    ?.trim().replace(/\)$/, "");
  // 0.9.48: diagnostik jalur aman dari backend (status per jalur,
  // tanpa secret) ikut tampil agar penolakan bisa dibedah.
  const trail = text.match(/jalur:([a-z0-9:,\-]+)/i)?.[1];
  const base = reason ? `${m[0]} — alasan server: ${reason}` : m[0];
  return trail && !base.includes("jalur:") ? `${base} jalur:${trail}` : base;
}

// 0.9.42 akar bug grup: akun Terhubung (authenticated) yang punya
// accountError basi (mis. kuota MH-KUOTA-05 HTTP 500 / page-error)
// dulu dibuang dari anggota eligible sehingga toast "Tidak ada
// anggota terhubung" muncul padahal chat pribadi jalan. Auth
// terbukti mengalahkan error diagnostik; unknown+error tetap
// ditahan, logged_out tidak pernah eligible.
export function groupMemberEligible(
  authState: string, hasPageError: boolean,
): boolean {
  if (authState === "authenticated") return true;
  return authState === "unknown" && !hasPageError;
}

// 0.9.43: bar Tutup/Kembali webview login tampil hanya bila login
// view akun itu memang dibuka user dan webview-nya foreground.
// Akun Terhubung mode chat bawaan (lightweight) webview-nya
// disembunyikan backend, jadi bar tidak tampil; Buka Muse
// (lightweight=false) tetap foreground dan butuh tombol Tutup.
export function loginViewBarVisible(
  loginUuid: string, authState: string | undefined,
  lightweightChat: boolean | undefined,
): boolean {
  if (!loginUuid) return false;
  return !(authState === "authenticated" && lightweightChat !== false);
}

// Keterangan mode grup persis bahasa Reyhan (0.9.42), satu sumber
// untuk panel mode, hint chat, dan form buat grup.
export const GROUP_MODE_DESC: Record<string, string> = {
  parallel: "Semua jawab barengan, bandingin jawaban.",
  review: "Satu bikin, lain ngoreksi. Minimal 2 peserta.",
  a2a_relay: "Bergiliran nyambungin jawaban peserta sebelumnya.",
  commander: "Pemimpin bagi tugas, lalu satukan hasil.",
};

// Pesan hasil sinkron kuota: sukses hanya bila ada data valid masuk.
// Tanpa akun yang dicoba (0,0) bukan kegagalan sinkron: MH-KUOTA-02.
export function quotaSyncMessage(
  attempted: number, succeeded: number, detail?: unknown,
): string {
  if (attempted <= 0)
    return "Belum ada akun terhubung untuk disinkronkan kuotanya. (MH-KUOTA-02)";
  if (succeeded >= attempted) return "Kuota disinkronkan.";
  if (succeeded > 0)
    return "Kuota sebagian disinkronkan. Sisanya memakai data terakhir.";
  const label = quotaErrorLabel(detail) ?? "MH-KUOTA-01";
  return `Kuota belum bisa disinkronkan. Data terakhir tetap ditampilkan. (${label})`;
}

export const clampPercent = (n: number): number =>
  Math.min(100, Math.max(0, Math.round(n)));

// Rata-rata sisa kuota hanya dari akun yang datanya ada; persen
// di-clamp 0-100 agar data backend menyimpang tidak tampil mustahil.
export function quotaSummary(
  percents: readonly (number | null | undefined)[],
): { avg: number | null; counted: number; total: number } {
  const valid = percents.filter(
    (p): p is number => p != null && Number.isFinite(p));
  return {
    avg: valid.length
      ? clampPercent(valid.reduce((s, p) => s + clampPercent(p), 0) / valid.length)
      : null,
    counted: valid.length,
    total: percents.length,
  };
}

// Sapaan Beranda generik: nama pengguna opsional dari Pengaturan.
export function greeting(name?: string | null): string {
  const n = (name || "").trim().replace(/\s+/g, " ").slice(0, 40);
  return n ? `Halo, ${n}` : "Halo";
}

/* ---------- status pesan & ronde ---------- */

export const WORKING_STATUSES = new Set(
  ["queued", "sending", "streaming", "waiting_approval"]);

// Centang pesan user dari agregat balasan sesudahnya (sampai pesan user
// berikutnya), bukan dari satu balasan saja. Tanpa data "dibaca" nyata
// dari backend, status terbaik adalah "sent" (centang tunggal, tidak
// biru) — jangan mengarang tanda dibaca.
export function tickState(
  ownStatus: string, replyStatuses: readonly string[],
): "working" | "failed" | "sent" {
  if (WORKING_STATUSES.has(ownStatus)) return "working";
  if (ownStatus === "error" || ownStatus === "needs_auth") return "failed";
  if (replyStatuses.some((s) => WORKING_STATUSES.has(s))) return "working";
  if (replyStatuses.some((s) => s === "error" || s === "needs_auth"))
    return "failed";
  return "sent";
}

// Label bubble bekerja per akun. stageLabel backend bisa Mandarin:
// terjemahkan yang dikenal, sisanya label generik dari status — UI
// tidak pernah menampilkan Mandarin mentah.
const STAGE_LABELS: Record<string, string> = {
  "方案初稿": "Menyiapkan draf awal…",
  "交叉评审": "Meninjau draf…",
  "综合定稿": "Menyusun hasil akhir…",
  "指挥拆解": "Membagi tugas…",
  "Berpikir…": "Sedang berpikir…",
};
export function workingLabel(
  status: string, stageLabel?: string | null,
): string {
  if (status === "queued") return "Menunggu giliran…";
  if (status === "waiting_approval") return "Menunggu persetujuan…";
  const stage = (stageLabel ?? "").trim();
  if (STAGE_LABELS[stage]) return STAGE_LABELS[stage];
  if (stage.startsWith("重新汇总")) return "Merangkum ulang…";
  if (/berpikir/i.test(stage)) return "Sedang berpikir…";
  return status === "streaming" ? "Menyiapkan balasan…" : "Sedang berpikir…";
}

// Progres ronde ini: balasan setelah pesan user terakhir. Total hanya
// dari pesan yang benar-benar ada di snapshot, tidak dikarang. Bila
// keyOf diberikan, satu pengirim dihitung sekali (placeholder +
// final pengirim yang sama bukan dua peserta): status TERAKHIR
// pengirim itu yang dihitung.
export function roundProgress<M extends { role: string; status: string }>(
  msgs: readonly M[], keyOf?: (m: M) => string,
): { working: number; done: number; failed: number; total: number } {
  let start = 0;
  msgs.forEach((m, i) => { if (m.role === "user") start = i + 1; });
  const round = msgs.slice(start).filter((m) => m.role !== "user");
  const best = new Map<string, string>();
  round.forEach((m, i) => best.set(keyOf ? keyOf(m) : String(i), m.status));
  const statuses = [...best.values()];
  return {
    working: statuses.filter((s) => WORKING_STATUSES.has(s)).length,
    done: statuses.filter((s) => s === "done").length,
    failed: statuses.filter(
      (s) => s === "error" || s === "needs_auth").length,
    total: statuses.length,
  };
}

/* ---------- target & mode grup ---------- */

// Satu sumber kebenaran routing = chip "Ke", bukan mention di teks.
// "__all__" = Semua: targetMembers eksplisit semua anggota eligible.
// "__auto__" = Otomatis: targetMembers null + autoChannels, backend
// memilihkan satu akun peserta. Selain itu uuid akun tujuan tunggal:
// targetMembers [akun itu]. Mode grup tetap berlaku atas peserta itu.
export const ALL_TARGET = "__all__";
export const AUTO_TARGET = "__auto__";
export function groupTargetPayload(
  target: string, eligibleUuids: readonly string[],
): {
  targetMembers: { providerId: string; uuid: string }[] | null;
  autoChannels: string[] | null;
} {
  if (target === AUTO_TARGET)
    return { targetMembers: null, autoChannels: ["muse"] };
  const uuids = target === ALL_TARGET ? [...eligibleUuids] : [target];
  return {
    targetMembers: uuids.map((uuid) => ({ providerId: "muse", uuid })),
    autoChannels: null,
  };
}

// Petunjuk mode yang jujur terhadap kombinasi mode + target chip.
// Backend menerapkan mode atas peserta terpilih: Komandan memimpin
// pekerja, Estafet satu rantai berurutan, Review butuh >=2 peserta.
export function modeHint(
  mode: string, target: string, eligibleCount: number,
): string {
  const explicit = target !== AUTO_TARGET;
  const count = target === ALL_TARGET ? eligibleCount : explicit ? 1 : 0;
  switch (mode) {
    case "commander":
      if (eligibleCount < 2)
        return `${GROUP_MODE_DESC.commander} Butuh minimal 1 pekerja selain komandan.`;
      return explicit
        ? `${GROUP_MODE_DESC.commander} Pekerja: anggota terpilih.`
        : `${GROUP_MODE_DESC.commander} Satu pekerja dipilihkan otomatis.`;
    case "a2a_relay":
      return target === ALL_TARGET
        ? `${GROUP_MODE_DESC.a2a_relay} Melewati semua anggota terpilih.`
        : explicit
          ? `${GROUP_MODE_DESC.a2a_relay} Mulai dari anggota terpilih.`
          : `${GROUP_MODE_DESC.a2a_relay} Mulai dari satu akun yang dipilihkan otomatis.`;
    case "review":
      if (count < 2)
        return `${GROUP_MODE_DESC.review} Pilih Semua atau ganti mode.`;
      return `${GROUP_MODE_DESC.review} Draf awal, koreksi, lalu hasil akhir.`;
    default:
      return explicit
        ? `Paralel: ${GROUP_MODE_DESC.parallel.charAt(0).toLowerCase()}${GROUP_MODE_DESC.parallel.slice(1)}`
        : "Paralel: satu akun dipilihkan otomatis untuk menjawab.";
  }
}

/* ---------- mention di teks vs chip ---------- */

// Mention yang dikenal backend (@Semua/@everyone/@all/@NamaAnggota)
// mengalahkan targetMembers. Chip adalah sumber kebenaran, jadi
// mention seperti itu di draft harus dibersihkan/ditolak, kecuali di
// blok kode berpagar dan kutipan yang memang diabaikan backend.
const MENTION_ALL = ["semua", "everyone", "all"];
function mentionRegex(names: readonly string[]): RegExp | null {
  const all = [...MENTION_ALL, ...names.map((n) => n.trim()).filter(Boolean)]
    .sort((a, b) => b.length - a.length)
    .map((n) => n.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  if (!all.length) return null;
  return new RegExp(
    `(^|[^A-Za-z0-9])@(${all.join("|")})(?![A-Za-z0-9_-])`, "gi");
}
function mapRoutingLines(
  text: string, fn: (line: string) => string,
): string {
  let inFence = false;
  return text.split("\n").map((line) => {
    if (/^\s*```/.test(line)) { inFence = !inFence; return line; }
    if (inFence || /^\s*>/.test(line)) return line;
    return fn(line);
  }).join("\n");
}
export function findKnownMention(
  text: string, names: readonly string[],
): string | null {
  const re = mentionRegex(names);
  if (!re) return null;
  let found: string | null = null;
  mapRoutingLines(text, (line) => {
    if (!found) found = line.match(re)?.[0]?.trim().replace(/^[^@]*/, "") ?? null;
    return line;
  });
  return found;
}
export function stripKnownMentions(
  text: string, names: readonly string[],
): string {
  const re = mentionRegex(names);
  if (!re) return text;
  return mapRoutingLines(text, (line) => {
    const stripped = line.replace(re, "$1");
    return (stripped === line ? line
      : stripped.replace(/^[ \t]+/, "").replace(/[ \t]{2,}/g, " "))
      .trimEnd();
  });
}

export function workflowLabel(mode: string): string {
  switch (mode) {
    case "review": return "Review";
    case "a2a_relay": return "Estafet";
    case "commander": return "Komandan";
    default: return "Diskusi paralel";
  }
}

/* ---------- lampiran ---------- */

export const MAX_ATTACHMENTS = 6;              // batas backend per kirim
export const MAX_ATTACHMENT_TOTAL = 20 * 1024 * 1024;

// Null = boleh; selain itu pesan jujur untuk pengguna. Dicek sebelum
// berkas dibaca agar pilihan besar tidak membebani memori.
export function attachmentError(
  existingSizes: readonly number[], incomingSizes: readonly number[],
): string | null {
  if (existingSizes.length + incomingSizes.length > MAX_ATTACHMENTS)
    return `Maksimal ${MAX_ATTACHMENTS} lampiran per pesan.`;
  const total = [...existingSizes, ...incomingSizes]
    .reduce((s, n) => s + n, 0);
  if (total > MAX_ATTACHMENT_TOTAL)
    return "Total lampiran lebih dari 20 MB. Kurangi atau pilih berkas lebih kecil.";
  return null;
}

/* ---------- snapshot, patch, stream ---------- */

// Snapshot lama (stateVersion lebih kecil) tidak boleh menimpa yang
// baru. Versi hilang = backend lama, terima apa adanya.
export function isNewerSnapshot(
  current: number | null | undefined, next: number | null | undefined,
): boolean {
  if (current == null || next == null) return true;
  return next >= current;
}

interface PatchMsg { id: string; status?: string; content?: string }
interface PatchGroup<M extends PatchMsg> { id: string; messages: M[] }

// Terapkan patch satu pesan grup (manager-group-message-patch):
// ganti pesan ber-id sama, tambahkan bila belum ada. Grup tak dikenal
// dikembalikan apa adanya (referensi sama = tidak ada perubahan).
export function applyGroupMessagePatch<M extends PatchMsg, G extends PatchGroup<M>>(
  groups: readonly G[], groupId: string, message: M,
): G[] {
  if (!groups.some((g) => g.id === groupId)) return groups as G[];
  return groups.map((g) => {
    if (g.id !== groupId) return g;
    const i = g.messages.findIndex((m) => m.id === message.id);
    const messages = i >= 0
      ? g.messages.map((m, j) => (j === i ? message : m))
      : [...g.messages, message];
    return { ...g, messages };
  });
}

// Teks streaming (manager-stream-text): kunci "group:<id>", isi
// kumulatif. Isi yang lebih pendek dari yang sudah tampil adalah
// potongan basi dan diabaikan.
export function applyStreamText<M extends PatchMsg, G extends PatchGroup<M>>(
  groups: readonly G[], key: string, msgId: string, content: string,
): G[] {
  if (!key.startsWith("group:")) return groups as G[];
  const groupId = key.slice(6);
  const group = groups.find((g) => g.id === groupId);
  const msg = group?.messages.find((m) => m.id === msgId);
  if (!group || !msg || content.length < (msg.content ?? "").length)
    return groups as G[];
  if (content === msg.content) return groups as G[];
  return applyGroupMessagePatch(groups, groupId, { ...msg, content } as M);
}

const STATUS_RANK: Record<string, number> = {
  queued: 0, sending: 1, streaming: 2, waiting_approval: 2,
  error: 3, needs_auth: 3, done: 3,
};
// Snapshot yang dibuat sebelum patch bisa tiba sesudah patch: pesan
// hasil patch yang statusnya lebih maju / isinya lebih panjang tidak
// boleh mundur oleh snapshot itu.
export const TERMINAL_STATUSES = new Set(["done", "error", "needs_auth"]);
export function mergePatchedMessages<M extends PatchMsg>(
  local: readonly M[], next: readonly M[], patchedIds: ReadonlySet<string>,
): M[] {
  if (!patchedIds.size) return next as M[];
  const rank = (s?: string) => STATUS_RANK[s ?? ""] ?? 0;
  const merged = next.map((m) => {
    if (!patchedIds.has(m.id)) return m;
    const mine = local.find((x) => x.id === m.id);
    if (!mine) return m;
    if (rank(mine.status) > rank(m.status)) return mine;
    if (rank(mine.status) === rank(m.status) &&
        (mine.content ?? "").length > (m.content ?? "").length)
      return { ...m, content: mine.content };
    return m;
  });
  // Snapshot berikutnya belum memuat pesan hasil patch: yang terminal
  // dipertahankan (kalau dibuang, UI macet "Menyiapkan…" selamanya);
  // yang masih bekerja boleh hilang mengikuti snapshot.
  const nextIds = new Set(next.map((m) => m.id));
  for (const [i, mine] of local.entries()) {
    if (!patchedIds.has(mine.id) || nextIds.has(mine.id) ||
        !TERMINAL_STATUSES.has(mine.status ?? "")) continue;
    // Sisipkan sebelum pesan snapshot pertama yang di lokal ada
    // sesudahnya, agar urutan ronde tidak berubah.
    const after = new Set(local.slice(i + 1).map((m) => m.id));
    const at = merged.findIndex((m) => after.has(m.id));
    if (at < 0) merged.push(mine); else merged.splice(at, 0, mine);
  }
  return merged;
}

// Placeholder bekerja hanya digantikan balasan final pengirim yang
// sama DI RONDE YANG SAMA (sebelum pesan user berikutnya); balasan
// ronde berikut tidak membersihkan centang/status ronde lama.
export function isSuperseded<
  M extends { role: string; status: string; content?: string;
    media?: unknown[] | null },
>(msgs: readonly M[], i: number, senderKey: (m: M) => string): boolean {
  const m = msgs[i];
  for (let j = i + 1; j < msgs.length; j++) {
    const n = msgs[j];
    if (n.role === "user") return false;
    // Final bermedia tanpa teks juga menggantikan placeholder.
    if (senderKey(n) === senderKey(m) && !WORKING_STATUSES.has(n.status) &&
        ((n.content ?? "").trim() !== "" || (n.media?.length ?? 0) > 0))
      return true;
  }
  return false;
}

/* ---------- identitas pengirim ---------- */

// UUID pengirim dari payload bila ada (sender AccountKey /
// senderAccountId / senderUuid); nama hanya cadangan bila UUID
// benar-benar tidak ada, agar alias duplikat tidak salah akun.
export function senderUuidOf(m: {
  sender?: { uuid?: string | null } | null;
  senderAccountId?: string | null; senderUuid?: string | null;
}): string {
  return (m.sender?.uuid || m.senderAccountId || m.senderUuid || "").trim();
}

/* ---------- idempotensi & antrean ---------- */

function fnv1a(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193);
  }
  return (h >>> 0).toString(16).padStart(8, "0");
}
// Sidik jari payload kirim: isi + target + mode + lampiran. ID
// submission hanya dipakai ulang untuk payload yang persis sama
// (retry sesudah hasil tak diketahui); payload beda = ID baru.
export function submissionFingerprint(parts: {
  kind: string; id: string; content: string; target?: string | null;
  mode?: string | null;
  attachments?: readonly { name: string; size: number; mimeType: string;
    dataBase64?: string }[];
}): string {
  const atts = (parts.attachments ?? []).map((a) =>
    [a.name, a.size, a.mimeType,
     a.dataBase64 ? fnv1a(a.dataBase64) : ""].join(":")).join("|");
  return fnv1a([parts.kind, parts.id, parts.content,
    parts.target ?? "", parts.mode ?? "", atts].join("\n"));
}

// Drain antrean sampai kosong, termasuk item yang masuk SELAGI item
// sebelumnya dikirim (pesan ketiga dan seterusnya tidak macet).
// send mengembalikan false untuk berhenti (mis. hasil tak diketahui).
export async function drainQueueLoop<T>(
  take: () => T | undefined,
  send: (item: T) => Promise<boolean>,
): Promise<void> {
  for (;;) {
    const item = take();
    if (item === undefined) return;
    if (!(await send(item))) return;
  }
}

/* ---------- umur kuota ---------- */

export function quotaAgeLabel(
  syncedAtMs: number | null | undefined, nowMs: number,
): string {
  if (!syncedAtMs) return "waktu sinkron tidak diketahui";
  const mins = Math.max(0, Math.floor((nowMs - syncedAtMs) / 60_000));
  if (mins < 1) return "baru saja disinkronkan";
  if (mins < 60) return `disinkronkan ${mins} menit lalu`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `disinkronkan ${hours} jam lalu`;
  return `disinkronkan ${Math.floor(hours / 24)} hari lalu (data lama)`;
}
// Kesegaran rata-rata kuota dinilai dari data TERTUA yang ikut
// dihitung, bukan yang terbaru; umur tak diketahui dinyatakan jujur.
export function quotaFreshness(
  rows: readonly { percent?: number | null; syncedAtMs?: number | null }[],
  nowMs: number,
): { counted: number; oldestMs: number | null; unknownAge: number;
     stale: number } {
  const counted = rows.filter((r) => r.percent != null &&
    Number.isFinite(r.percent));
  const known = counted.map((r) => r.syncedAtMs).filter(
    (v): v is number => !!v);
  return {
    counted: counted.length,
    oldestMs: known.length ? Math.min(...known) : null,
    unknownAge: counted.length - known.length,
    stale: known.filter((v) => nowMs - v > 24 * 3600_000).length,
  };
}
// Backend: maks 30 dtk menunggu sinkron lain + 20 dtk per akun
// berurutan. Timeout frontend harus menampung itu, bukan 60 dtk tetap.
export const quotaSyncTimeoutMs = (authenticated: number): number =>
  35_000 + Math.max(0, authenticated) * 21_000;

/* ---------- label sistem & notice (anti-Han mentah) ---------- */

export const hasCjk = (s?: string | null): boolean =>
  /[\u3400-\u9fff\uf900-\ufaff]/.test(s ?? "");
// Label sistem (tahap tugas, pemilik tugas, nama pengirim mentah):
// yang mengandung Han diganti fallback Indonesia. Isi pesan dan nama
// pilihan pengguna tidak melewati fungsi ini.
export function cleanSystemLabel(
  raw: string | null | undefined, fallback: string,
): string {
  const s = (raw ?? "").trim();
  return !s || hasCjk(s) ? fallback : s;
}
// Snapshot.notice: tampilkan hanya teks pendek bersih. Yang berisi
// Han, path berkas, atau error mentah diganti pemberitahuan generik
// jujur — detail mentahnya tidak pernah ke UI.
export function sanitizeNotice(raw?: string | null): string | null {
  const s = (raw ?? "").trim().replace(/\s+/g, " ");
  if (!s) return null;
  if (hasCjk(s) || s.length > 240 ||
      /(?:^|\s)(?:\/[\w.-]+){2,}|[A-Za-z]:\\|~\/|\.(?:rs|db|sqlite|toml)\b|panic|backtrace|stack trace/i
        .test(s))
    return "Ada pemberitahuan sistem yang tidak bisa ditampilkan. " +
      "Bila ada yang tidak beres, tutup lalu buka lagi aplikasinya.";
  return s;
}
// backgroundUrl masuk style url("…"): hanya data:image base64 murni
// yang diterima; quote/paren/spasi = tolak (anti CSS injection).
export function safeBackgroundUrl(u?: string | null): string {
  const s = (u ?? "").trim();
  return /^data:image\/(?:png|jpe?g|gif|webp);base64,[A-Za-z0-9+/=]+$/
    .test(s) ? s : "";
}

/* ---------- bukti kirim timeout & antrean ---------- */

// Bukti pesan timeout diterima backend. Pribadi HANYA remoteId
// "client:<subId>:…" — kesamaan isi bukan bukti (pesan sama bisa
// memang dikirim dua kali). Grup: pesan ber-id clientMsgId.
export function isUnknownProven(
  kind: "direct" | "grup", subId: string,
  msgs: readonly { id: string; role: string; remoteId?: string | null }[],
): boolean {
  if (kind === "grup") return msgs.some((m) => m.id === subId);
  return msgs.some((m) => m.role === "user" &&
    (m.remoteId ?? "").startsWith(`client:${subId}:`));
}
// Buang paling banyak SATU item antre ber-fingerprint sama (kirim
// ulang yang terbukti diterima); sisanya bisa pesan yang memang
// sengaja diantrekan dua kali.
export function dropFirstFingerprint<T extends { fingerprint: string }>(
  queue: readonly T[], fingerprint: string,
): T[] {
  const i = queue.findIndex((q) => q.fingerprint === fingerprint);
  return i < 0 ? [...queue]
    : [...queue.slice(0, i), ...queue.slice(i + 1)];
}
// Antrean persisten divalidasi sebelum auto-drain: akun/grup masih
// ada & bisa kirim, mode grup belum berubah, target masih sah.
// Null = boleh kirim; selain itu alasan untuk draft + pemberitahuan.
export function queuedSendStaleReason(
  item: { kind: "direct" | "grup"; mode: string; target: string },
  ctx: { exists: boolean; canSend: boolean; mode?: string;
    targetOk?: boolean },
): string | null {
  if (!ctx.exists) return "chat tujuan sudah tidak ada";
  if (!ctx.canSend) return "akun tujuan belum login atau tidak tersedia";
  if (item.kind === "grup" && item.mode && ctx.mode &&
      item.mode !== ctx.mode) return "mode grup berubah sejak pesan diantrekan";
  if (item.kind === "grup" && ctx.targetOk === false)
    return "tujuan pesan sudah tidak tersedia";
  return null;
}
// Batas gambar profil/latar sebelum decode penuh: berkas & dimensi
// raksasa ditolak agar canvas tidak kehabisan memori.
export function imageTooLarge(
  sizeBytes: number, width = 0, height = 0,
): boolean {
  return sizeBytes > 20 * 1024 * 1024 || width > 12_000 ||
    height > 12_000 || width * height > 50_000_000;
}
// Kuota perlu sinkron sesudah unlock: ada akun authenticated yang
// kuotanya tidak diketahui atau basi (>1 jam / waktu tak diketahui).
export function quotaNeedsSync(
  accounts: readonly { authState: string; quotaPercent?: number | null;
    quotaSyncedAtMs?: number | null }[],
  nowMs: number,
): boolean {
  return accounts.some((a) => a.authState === "authenticated" &&
    (a.quotaPercent == null || !a.quotaSyncedAtMs ||
      nowMs - a.quotaSyncedAtMs > 3600_000));
}

/* ---------- kartu pilihan muse_options ---------- */

// Format backend persis: blok [[muse_options]] berisi baris "- label"
// lalu [[/muse_options]]. Blok di dalam pagar kode bukan tombol;
// blok belum tertutup (streaming) markernya disembunyikan tanpa
// tombol. Label dedupe, maks 10, urutan dipertahankan.
export function parseMuseOptions(content: string): {
  text: string; options: string[];
} {
  const lines = (content ?? "").replace(/\r\n/g, "\n").split("\n");
  const out: string[] = []; const options: string[] = [];
  let inFence = false;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*```/.test(line)) { inFence = !inFence; out.push(line); continue; }
    if (inFence || line.trim() !== "[[muse_options]]") {
      out.push(line); continue;
    }
    // Kumpulkan baris "- label" sampai penutup.
    const labels: string[] = []; let j = i + 1; let closed = false;
    for (; j < lines.length; j++) {
      const t = lines[j].trim();
      if (t === "[[/muse_options]]") { closed = true; break; }
      if (t.startsWith("- ")) labels.push(t.slice(2).trim());
      else if (t !== "") break;
    }
    if (closed) {
      for (const label of labels)
        if (label && !options.includes(label) && options.length < 10)
          options.push(label);
      i = j;
    } else {
      // Belum tertutup: buang marker + baris pilihan yang sudah
      // tiba; baris lain sesudahnya tetap tampil sebagai teks.
      i = j - 1;
    }
  }
  return { text: out.join("\n"), options };
}

/* ---------- markdown aman (tanpa dependensi) ---------- */

export const escapeHtml = (s: unknown): string =>
  String(s ?? "").replace(/[&<>"']/g, (c) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;",
       "'": "&#39;" }[c]!));

// Inline pada teks yang SUDAH di-escape: kode dilindungi placeholder,
// link hanya http/https, lalu bold/italic. HTML mentah tidak pernah
// lolos karena escape terjadi sebelum semua ini.
function mdInline(escaped: string): string {
  const held: string[] = [];
  const hold = (html: string): string => {
    held.push(html); return `\u0000${held.length - 1}\u0000`;
  };
  let s = escaped.replace(/`([^`\n]+)`/g,
    (_, code: string) => hold(`<code>${code}</code>`));
  s = s.replace(/\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)/g,
    (whole, text: string, url: string) =>
      /&(?:quot|#39|lt|gt);/.test(url) ? whole
        : hold(`<a href="${url}" rel="noopener noreferrer">` +
            `${mdEmphasis(text)}</a>`));
  s = mdEmphasis(s);
  return s.replace(/\u0000(\d+)\u0000/g, (_, n: string) => held[Number(n)]);
}
function mdEmphasis(s: string): string {
  return s
    .replace(/\*\*([^*\n]+)\*\*/g, "<strong>$1</strong>")
    .replace(/__([^_\n]+)__/g, "<strong>$1</strong>")
    .replace(/\*([^*\n]+)\*/g, "<em>$1</em>")
    .replace(/(^|[^A-Za-z0-9_])_([^_\n]+)_(?![A-Za-z0-9_])/g, "$1<em>$2</em>");
}
// Subset markdown pesan assistant: heading, daftar, kutipan, garis,
// pagar kode, paragraf. Tabel tampil sebagai teks biasa.
// Judul ringkas panel kanan/beranda: markdown dilucuti, bukan
// "**teks**" mentah. Teks tetap di-escape pemanggil.
export function stripMarkdown(text: string): string {
  return (text ?? "")
    .replace(/```[a-zA-Z0-9_-]*\n?/g, "")
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/__([^_]+)__/g, "$1")
    .replace(/\*([^*\n]+)\*/g, "$1")
    .replace(/`([^`\n]+)`/g, "$1")
    .replace(/^\s{0,3}#{1,6}\s+/gm, "")
    .replace(/^\s*>\s?/gm, "")
    .replace(/^\s*[-*+]\s+/gm, "")
    .trim();
}
export function renderMarkdown(text: string): string {
  const lines = escapeHtml((text ?? "").replace(/\r\n/g, "\n")).split("\n");
  const out: string[] = [];
  let para: string[] = []; let list: string[] = []; let listTag = "";
  let quote: string[] = [];
  const flushPara = (): void => {
    if (para.length) out.push(`<p>${para.map(mdInline).join("<br>")}</p>`);
    para = [];
  };
  const flushList = (): void => {
    if (list.length)
      out.push(`<${listTag}>${list.map((li) =>
        `<li>${mdInline(li)}</li>`).join("")}</${listTag}>`);
    list = []; listTag = "";
  };
  const flushQuote = (): void => {
    if (quote.length)
      out.push(`<blockquote>${quote.map(mdInline).join("<br>")}</blockquote>`);
    quote = [];
  };
  const flushAll = (): void => { flushPara(); flushList(); flushQuote(); };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*```/.test(line)) {
      flushAll();
      const code: string[] = [];
      for (i += 1; i < lines.length && !/^\s*```/.test(lines[i]); i++)
        code.push(lines[i]);
      out.push(`<pre><code>${code.join("\n")}</code></pre>`);
      continue;
    }
    const heading = line.match(/^(#{1,6})\s+(.+)$/);
    const ul = line.match(/^\s*[-*+]\s+(.+)$/);
    const ol = line.match(/^\s*\d+[.)]\s+(.+)$/);
    const quoted = line.match(/^\s*&gt;\s?(.*)$/);
    if (!line.trim()) { flushAll(); continue; }
    if (heading) {
      flushAll();
      const level = Math.min(4, heading[1].length + 2);
      out.push(`<h${level}>${mdInline(heading[2].trim())}</h${level}>`);
    } else if (/^\s*(?:-{3,}|\*{3,}|_{3,})\s*$/.test(line)) {
      flushAll(); out.push("<hr>");
    } else if (quoted) {
      flushPara(); flushList(); quote.push(quoted[1]);
    } else if (ul || ol) {
      flushPara(); flushQuote();
      const tag = ul ? "ul" : "ol";
      if (listTag && listTag !== tag) flushList();
      listTag = tag; list.push((ul ?? ol)![1]);
    } else {
      flushList(); flushQuote(); para.push(line.trim());
    }
  }
  flushAll();
  return out.join("");
}

/* ---------- Tahap 2 desktop: Beranda, Skill, Aktivitas ---------- */
// Rata-rata sisa hanya akun login berdata persen; logout tidak dihitung.
// Muse hanya memberi persen, jadi tidak ada total token karangan.
export function berandaSummary(
  accounts: readonly { authState: string; quotaPercent?: number | null }[],
): { avg: number | null; counted: number; loggedIn: number; needLogin: number } {
  const logged = accounts.filter((a) => a.authState === "authenticated");
  const { avg, counted } = quotaSummary(logged.map((a) => a.quotaPercent));
  return { avg, counted, loggedIn: logged.length,
    needLogin: accounts.length - logged.length };
}
// Link repo skill: hanya https://github.com/<owner>/<repo> yang sah.
export function parseGithubRepo(raw: string):
  { owner: string; repo: string; url: string } | null {
  const m = raw.trim().match(
    /^https:\/\/github\.com\/([A-Za-z0-9_.-]+)\/([A-Za-z0-9_.-]+?)(?:\.git)?\/?$/);
  if (!m) return null;
  return { owner: m[1], repo: m[2], url: `https://github.com/${m[1]}/${m[2]}` };
}
export const skillInstallMessage = (repoUrl: string): string =>
  `${repoUrl} pasang skill ini`;
export const skillRemoveMessage = (repo: string, skill: string): string =>
  `${repo} ${skill} skill ini mohon di hapus`;
// Kelas Aktivitas dari status nyata pesan/kartu tugas.
export function activityClass(status: string):
  "aktif" | "persetujuan" | "selesai" {
  if (status === "waiting_approval" || status === "blocked") return "persetujuan";
  if (status === "done" || status === "completed") return "selesai";
  return "aktif";
}

/* ---------- Tahap 3: keamanan backend + mikrofon ---------- */
// Label & validasi murni untuk panel Keamanan; status nyata selalu
// dari backend, fungsi ini tidak mengarang keadaan.
export const COMPUTER_KINDS = ["open_app", "type_text", "click"] as const;
export function computerKindLabel(kind: string): string {
  switch (kind) {
    case "open_app": return "Buka aplikasi";
    case "type_text": return "Ketik teks";
    case "click": return "Klik";
    default: return "Aksi lain";
  }
}
// Null = boleh masuk antrean; selain itu pesan jujur. Detail dibatasi
// agar antrean persetujuan tetap terbaca manusia.
export function computerDetailError(kind: string, detail: string): string | null {
  if (!(COMPUTER_KINDS as readonly string[]).includes(kind))
    return "Jenis aksi tidak dikenal.";
  const d = (detail ?? "").trim();
  if (!d) return "Detail aksi wajib diisi.";
  if (d.length > 500) return "Detail aksi maksimal 500 karakter.";
  if (/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(d))
    return "Detail aksi mengandung karakter kontrol yang tidak diizinkan.";
  return null;
}
export function computerStatusLabel(
  s: { enabled: boolean; platformSupported: boolean; pending: readonly unknown[] } | null,
): string {
  if (!s) return "Status belum terbaca dari backend.";
  if (!s.platformSupported)
    return "Platform ini tidak didukung untuk eksekusi computer use. Aksi yang disetujui hanya dicatat sebagai tidak didukung.";
  return s.enabled
    ? `Aktif. ${s.pending.length} aksi menunggu persetujuanmu; tidak ada aksi berjalan tanpa persetujuan.`
    : "Mati. Nyalakan untuk menerima permintaan aksi yang wajib kamu setujui satu per satu.";
}
export function bridgeStatusLabel(
  s: { enabled: boolean; listening: boolean; port: number | null } | null,
): string {
  if (!s) return "Status belum terbaca dari backend.";
  if (!s.enabled) return "Mati. Bridge loopback tidak mendengarkan koneksi apa pun.";
  return s.listening
    ? `Aktif dan mendengarkan di loopback${s.port ? ` port ${s.port}` : ""}.`
    : "Saklar aktif, tetapi bridge belum mendengarkan. Periksa lagi statusnya.";
}
export function remoteStatusLabel(
  s: { enabled: boolean; listening: boolean; address: string | null } | null,
): string {
  if (!s) return "Status belum terbaca dari backend.";
  if (!s.enabled) return "Mati. Tidak ada akses dari jauh yang dibuka.";
  return s.listening
    ? `Aktif di ${s.address ?? "alamat belum diketahui"} (loopback/LAN saja, bukan internet publik).`
    : "Saklar aktif, tetapi remote belum mendengarkan. Periksa lagi statusnya.";
}
export const normalizeBackupJadwal = (v: string): "harian" | "mingguan" =>
  v === "mingguan" ? "mingguan" : "harian";
export const backupJadwalLabel = (v: string): string =>
  normalizeBackupJadwal(v) === "mingguan" ? "Mingguan" : "Harian";
// Waktu backend bisa ISO string atau epoch angka (detik/milidetik).
export function secEpochMs(raw?: string | number | null): number | null {
  const s = String(raw ?? "").trim();
  if (!s) return null;
  const ms = /^\d+$/.test(s)
    ? Number(s) * (s.length <= 10 ? 1000 : 1)
    : Date.parse(s);
  return Number.isFinite(ms) && ms > 0 ? ms : null;
}
export function secTimeLabel(raw?: string | number | null, empty = "belum diketahui"): string {
  const s = String(raw ?? "").trim();
  if (!s) return empty;
  const ms = secEpochMs(s);
  if (ms == null) return s.slice(0, 40);
  return new Date(ms).toLocaleString("id-ID",
    { day: "numeric", month: "short", year: "numeric",
      hour: "2-digit", minute: "2-digit" });
}
// "" bila backend tidak memberi waktu kedaluwarsa (jangan dikarang).
export function expiryLabel(raw: string | number | null | undefined,
                            nowMs: number): string {
  const ms = secEpochMs(raw);
  if (ms == null) return "";
  return `${ms <= nowMs ? "Sudah kedaluwarsa" : "Kedaluwarsa"} ${secTimeLabel(ms)}`;
}

/* ---------- Tahap 5: heartbeat ekstensi + pairing remote ----------
   Kontrak backend (tahap3.rs): status ekstensi membawa connected +
   lastSeenAt; remote_access_status membawa scope "lan", pairingCode,
   pairingCodeExpiresAt, requests[], sessions[], activeSession.
   Command: remote_pairing_create_code, remote_pairing_join{address,code},
   remote_requests_list, remote_request_resolve{id,approve},
   remote_session_revoke{id}. Normalizer toleran alias field, tetapi
   tidak mengarang status: field absen = belum bisa dipastikan. */
export const EXT_HEARTBEAT_FRESH_MS = 90_000;
export function extensionConnLabel(s: {
  enabled: boolean; connected?: boolean | null;
  lastHeartbeatAt?: string | number | null;
  lastSeenAt?: string | number | null;
} | null, nowMs: number):
  { state: "terhubung" | "belum" | "tidak-diketahui"; label: string } {
  if (!s) return { state: "tidak-diketahui",
    label: "Status ekstensi belum terbaca dari backend." };
  const hb = secEpochMs(s.lastHeartbeatAt ?? s.lastSeenAt);
  const hbText = hb == null ? "" : ` Heartbeat terakhir ${secTimeLabel(hb)}.`;
  if (!s.enabled) return { state: "belum",
    label: `Belum terhubung — bridge ekstensi mati.${hbText}` };
  if (s.connected === true) return { state: "terhubung",
    label: `Terhubung — backend melaporkan ekstensi aktif.${hbText}` };
  if (s.connected === false) return { state: "belum",
    label: `Belum terhubung — backend belum menerima ekstensi.${hbText}` };
  if (hb == null) return { state: "tidak-diketahui",
    label: "Backend belum melaporkan heartbeat ekstensi, jadi status " +
      "terhubung belum bisa dipastikan dari sini." };
  return nowMs - hb <= EXT_HEARTBEAT_FRESH_MS
    ? { state: "terhubung", label: `Terhubung.${hbText}` }
    : { state: "belum",
        label: `Belum terhubung — heartbeat sudah lama.${hbText}` };
}
// Kode pairing sisi lain: trim saja (peka huruf), tanpa spasi/kontrol.
export function pairingCodeError(raw: string): string | null {
  const c = (raw ?? "").trim();
  if (!c) return "Kode pairing wajib diisi.";
  if (c.length < 4 || c.length > 64)
    return "Kode pairing harus 4–64 karakter.";
  if (/[\s\u0000-\u001f\u007f]/.test(c))
    return "Kode pairing tidak boleh mengandung spasi atau karakter kontrol.";
  return null;
}
type RawObj = Record<string, unknown>;
const asObj = (v: unknown): RawObj | null =>
  v && typeof v === "object" && !Array.isArray(v) ? v as RawObj : null;
const pickStr = (o: RawObj, keys: string[]): string => {
  for (const k of keys) {
    const v = o[k];
    if (typeof v === "string" && v.trim()) return v.trim();
    if (typeof v === "number" && Number.isFinite(v)) return String(v);
  }
  return "";
};
const pickTime = (o: RawObj, keys: string[]): string | number | null => {
  for (const k of keys) {
    const v = o[k];
    if (typeof v === "string" && v.trim()) return v.trim();
    if (typeof v === "number" && Number.isFinite(v)) return v;
  }
  return null;
};
const asList = (raw: unknown, keys: string[]): RawObj[] => {
  const arr = Array.isArray(raw) ? raw
    : keys.map((k) => asObj(raw)?.[k]).find(Array.isArray);
  return Array.isArray(arr)
    ? arr.map(asObj).filter((x): x is RawObj => x != null) : [];
};
export interface PairingRequest { id: string; deviceName: string;
  createdAt: string | number | null; expiresAt: string | number | null }
export function normalizePairingRequests(raw: unknown): PairingRequest[] {
  return asList(raw, ["requests", "pending", "items"])
    .filter((o) => {
      const st = pickStr(o, ["state", "status"]).toLowerCase();
      return !st || /pending|menunggu|waiting/.test(st);
    })
    .map((o) => ({
      id: pickStr(o, ["id", "requestId"]),
      deviceName: pickStr(o, ["deviceName", "name", "label", "peerName"]),
      createdAt: pickTime(o, ["createdAt", "requestedAt", "at"]),
      expiresAt: pickTime(o, ["expiresAt", "expiredAt"]),
    }))
    .filter((r) => r.id !== "");
}
export interface RemoteSession { id: string; deviceName: string;
  address: string; connectedAt: string | number | null;
  lastSeenAt: string | number | null }
export function normalizeRemoteSessions(raw: unknown): RemoteSession[] {
  return asList(raw, ["sessions", "activeSessions", "items"])
    .filter((o) => o.active !== false)
    .map((o) => ({
      id: pickStr(o, ["id", "sessionId"]),
      deviceName: pickStr(o, ["deviceName", "name", "label", "peerName"]),
      address: pickStr(o, ["address", "peerAddress", "remoteAddress"]),
      connectedAt: pickTime(o, ["startedAt", "connectedAt", "createdAt", "at"]),
      lastSeenAt: pickTime(o, ["lastSeenAt", "lastHeartbeatAt"]),
    }))
    .filter((r) => r.id !== "");
}
// Hasil remote_pairing_create_code = RemoteAccessStatus backend:
// {pairingCode, pairingCodeExpiresAt, ...} (alias lama tetap diterima).
export function normalizePairingCode(raw: unknown):
  { code: string; expiresAt: string | number | null } | null {
  const o = asObj(raw);
  if (!o) return null;
  const code = pickStr(o, ["pairingCode", "code"]);
  return code ? { code,
    expiresAt: pickTime(o,
      ["pairingCodeExpiresAt", "expiresAt", "expiredAt"]) } : null;
}
// Hasil dikte ditempel ke draft yang ada, tidak menimpanya.
export function appendTranscript(draft: string, transcript: string): string {
  const t = (transcript ?? "").trim().replace(/\s+/g, " ");
  if (!t) return draft;
  const d = draft ?? "";
  return d.trim() ? `${d.replace(/\s+$/, "")} ${t}` : t;
}
// Null = tidak perlu toast (pengguna sendiri yang berhenti).
export function speechErrorLabel(code: string): string | null {
  switch (code) {
    case "aborted": return null;
    case "not-allowed": case "service-not-allowed":
      return "Izin mikrofon ditolak. Izinkan mikrofon untuk Muse Hub di pengaturan perangkat, lalu coba lagi.";
    case "audio-capture":
      return "Mikrofon tidak ditemukan atau sedang dipakai aplikasi lain.";
    case "no-speech":
      return "Tidak ada suara terdengar. Coba lagi lebih dekat ke mikrofon.";
    case "network":
      return "Dikte suara gagal karena jaringan. Periksa koneksi lalu coba lagi.";
    case "language-not-supported":
      return "Bahasa Indonesia tidak didukung dikte suara di perangkat ini.";
    default:
      return "Dikte suara gagal. Coba lagi.";
  }
}

/* ---------- Tahap 4: akun terhubung, catatan, palet, backup ---------- */
// Cocok bila semua kata kunci muncul di salah satu teks (alias/role/email).
export function matchQuery(texts: readonly (string | null | undefined)[],
                           query: string): boolean {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = texts.filter(Boolean).join(" ").toLowerCase();
  return words.every((w) => hay.includes(w));
}
export interface AccountLike {
  alias: string; role?: string | null; accountEmail?: string | null;
  authState: string;
}
export function filterAccounts<T extends AccountLike>(
  list: readonly T[], query: string,
  filter: "semua" | "terhubung" | "belum",
): T[] {
  return list.filter((a) =>
    (filter === "semua" ||
      (filter === "terhubung" && a.authState === "authenticated") ||
      (filter === "belum" && a.authState !== "authenticated")) &&
    matchQuery([a.alias, a.role, a.accountEmail], query));
}

export const NOTE_MAX_COUNT = 200;
export const NOTE_MAX_TITLE = 120;
export const NOTE_MAX_BODY = 20_000;
export interface NoteLike {
  judul: string; isi: string; pin: boolean; updatedAt: number;
}
// Pin di atas, lalu terbaru diubah. Tidak mengubah array asal.
export function sortNotes<T extends NoteLike>(list: readonly T[]): T[] {
  return [...list].sort((a, b) =>
    Number(b.pin) - Number(a.pin) || b.updatedAt - a.updatedAt);
}
export function filterNotes<T extends NoteLike>(
  list: readonly T[], query: string,
): T[] {
  return sortNotes(list.filter((n) => matchQuery([n.judul, n.isi], query)));
}
// Pesan error validasi catatan (cermin batas backend), null = valid.
export function noteError(judul: string, isi: string, count: number,
                          isNew: boolean): string | null {
  if (!judul.trim() && !isi.trim()) return "Catatan kosong — isi judul atau isi dulu.";
  if (judul.trim().length > NOTE_MAX_TITLE)
    return `Judul maksimal ${NOTE_MAX_TITLE} karakter.`;
  if (isi.length > NOTE_MAX_BODY)
    return `Isi catatan maksimal ${NOTE_MAX_BODY.toLocaleString("id-ID")} karakter.`;
  if (isNew && count >= NOTE_MAX_COUNT)
    return `Catatan sudah ${NOTE_MAX_COUNT} — hapus yang lama dulu.`;
  return null;
}

export interface PaletteLike { label: string; sub?: string }
export function filterPalette<T extends PaletteLike>(
  items: readonly T[], query: string,
): T[] {
  return items.filter((i) => matchQuery([i.label, i.sub], query));
}
// Indeks pilihan palet bergerak melingkar; -1 bila daftar kosong.
export function paletteNextIndex(cur: number, delta: number,
                                 len: number): number {
  if (len <= 0) return -1;
  return ((cur + delta) % len + len) % len;
}

export const BACKUP_STEP_MS = { harian: 86_400_000, mingguan: 604_800_000 };
// Jatuh tempo backup otomatis: belum pernah berhasil = tempo sekarang.
export function backupDue(lastRunAt: number | null, now: number,
                          jadwal: string): boolean {
  if (lastRunAt == null) return true;
  return now >= lastRunAt + BACKUP_STEP_MS[normalizeBackupJadwal(jadwal)];
}
// Label status backup otomatis yang jujur: menunggu kata sandi bukan
// "berhasil" dan bukan "berjalan".
export function backupAutoLabel(s: {
  enabled: boolean; jadwal: string; waitingPassword?: boolean;
} | null): string {
  if (!s) return "Status belum terbaca dari backend.";
  if (!s.enabled) return "Mati. Backup terenkripsi manual tersedia di Pengaturan.";
  const j = backupJadwalLabel(s.jadwal).toLowerCase();
  return s.waitingPassword
    ? `Aktif, jadwal ${j} — menunggu kata sandi backup. Backup belum dibuat.`
    : `Aktif, jadwal ${j}.`;
}
