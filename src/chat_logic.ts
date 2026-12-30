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

// Pesan hasil sinkron kuota: sukses hanya bila ada data valid masuk.
// Tanpa akun yang dicoba (0,0) bukan kegagalan sinkron: MH-KUOTA-02.
export function quotaSyncMessage(attempted: number, succeeded: number): string {
  if (attempted <= 0)
    return "Belum ada akun terhubung untuk disinkronkan kuotanya. (MH-KUOTA-02)";
  if (succeeded >= attempted) return "Kuota disinkronkan.";
  if (succeeded > 0)
    return "Kuota sebagian disinkronkan. Sisanya memakai data terakhir.";
  return "Kuota belum bisa disinkronkan. Data terakhir tetap ditampilkan. (MH-KUOTA-01)";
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
// dari pesan yang benar-benar ada di snapshot, tidak dikarang.
export function roundProgress(
  msgs: readonly { role: string; status: string }[],
): { working: number; done: number; failed: number; total: number } {
  let start = 0;
  msgs.forEach((m, i) => { if (m.role === "user") start = i + 1; });
  const round = msgs.slice(start).filter((m) => m.role !== "user");
  return {
    working: round.filter((m) => WORKING_STATUSES.has(m.status)).length,
    done: round.filter((m) => m.status === "done").length,
    failed: round.filter(
      (m) => m.status === "error" || m.status === "needs_auth").length,
    total: round.length,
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
        return "Komandan butuh minimal 1 pekerja selain komandan.";
      return explicit
        ? "Komandan memimpin dan membagi tugas ke anggota terpilih sebagai pekerja."
        : "Komandan memimpin satu pekerja yang dipilihkan otomatis.";
    case "a2a_relay":
      if (target === ALL_TARGET)
        return "Estafet berurutan melewati semua anggota terpilih.";
      return explicit
        ? "Estafet mulai dari anggota terpilih, lalu diteruskan bergantian."
        : "Estafet mulai dari satu akun yang dipilihkan otomatis.";
    case "review":
      if (count < 2)
        return "Review butuh minimal 2 peserta. Pilih Semua atau ganti mode.";
      return "Review berurutan: draf awal, tinjauan, lalu hasil akhir.";
    default:
      return explicit
        ? "Target terpilih menjawab bersamaan."
        : "Satu akun dipilihkan otomatis untuk menjawab.";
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
export function mergePatchedMessages<M extends PatchMsg>(
  local: readonly M[], next: readonly M[], patchedIds: ReadonlySet<string>,
): M[] {
  if (!patchedIds.size) return next as M[];
  return next.map((m) => {
    if (!patchedIds.has(m.id)) return m;
    const mine = local.find((x) => x.id === m.id);
    if (!mine) return m;
    const rank = (s?: string) => STATUS_RANK[s ?? ""] ?? 0;
    if (rank(mine.status) > rank(m.status)) return mine;
    if (rank(mine.status) === rank(m.status) &&
        (mine.content ?? "").length > (m.content ?? "").length)
      return { ...m, content: mine.content };
    return m;
  });
}

// Placeholder bekerja hanya digantikan balasan final pengirim yang
// sama DI RONDE YANG SAMA (sebelum pesan user berikutnya); balasan
// ronde berikut tidak membersihkan centang/status ronde lama.
export function isSuperseded<
  M extends { role: string; status: string; content?: string },
>(msgs: readonly M[], i: number, senderKey: (m: M) => string): boolean {
  const m = msgs[i];
  for (let j = i + 1; j < msgs.length; j++) {
    const n = msgs[j];
    if (n.role === "user") return false;
    if (senderKey(n) === senderKey(m) && !WORKING_STATUSES.has(n.status) &&
        (n.content ?? "").trim() !== "") return true;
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
