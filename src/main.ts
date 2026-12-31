import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./styles.css";
import { ico, type IconName } from "./icons";
import {
  accountLabel, errorCode as chatErrorCode, errorText, quotaSyncMessage,
  clampPercent, tickState, workingLabel, roundProgress,
  ALL_TARGET, AUTO_TARGET, groupTargetPayload, workflowLabel, attachmentError,
  MAX_ATTACHMENTS, modeHint, findKnownMention, stripKnownMentions,
  isNewerSnapshot, applyGroupMessagePatch, applyStreamText,
  mergePatchedMessages, isSuperseded, senderUuidOf, submissionFingerprint,
  drainQueueLoop, quotaAgeLabel, quotaFreshness, quotaSyncTimeoutMs,
  TERMINAL_STATUSES, cleanSystemLabel, sanitizeNotice,
  safeBackgroundUrl, isUnknownProven, dropFirstFingerprint,
  queuedSendStaleReason, imageTooLarge, quotaNeedsSync,
  parseMuseOptions, renderMarkdown, berandaSummary, parseGithubRepo,
  skillInstallMessage, skillRemoveMessage, activityClass,
} from "./chat_logic";

const APP_VERSION = "0.9.30";

// Muse Hub Tahap 6 perbaikan — frontend Bahasa Indonesia, ikon SVG satu set (icons.ts).
// Data hanya dari backend (snapshot); tidak ada angka/kuota karangan.
// Error backend: hanya kode MH-* yang ditampilkan, teks mentah dibuang.

const app = document.querySelector<HTMLDivElement>("#app")!;

/* ---------- tipe data backend ---------- */
interface QuotaDetail {
  planLabel?: string | null; planValue?: string | null; planSubtext?: string | null;
  planUsedPercent?: number | null; extraLabel?: string | null; extraValue?: string | null;
  extraSubtext?: string | null; extraUsedPercent?: number | null;
}
interface Account {
  providerId: string; uuid: string; alias: string; accountEmail?: string | null;
  groupName?: string | null; role?: string | null; avatarColor?: string | null;
  profileAvatarUrl?: string | null; backgroundUrl?: string | null; avatarUrl?: string | null;
  quotaText?: string | null; quotaPercent?: number | null; quotaDetail?: QuotaDetail | null;
  quotaSyncedAtMs?: number | null;
  authState: "unknown" | "authenticated" | "logged_out"; createdAtMs?: number;
}
interface ApprovalOption { label: string; decision: string; destructive?: boolean }
interface PendingApproval {
  provider?: string; approvalId?: string; summary?: string;
  displayHint?: string | null; inputMode?: string | null;
  inputPlaceholder?: string | null; options?: ApprovalOption[];
}
interface Msg {
  id: string; role: string; senderName?: string | null; content: string;
  sender?: { providerId: string; uuid: string } | null;
  senderAccountId?: string | null; senderUuid?: string | null;
  createdAtMs?: number; status: string; error?: string | null; stageLabel?: string | null;
  media?: unknown[] | null; pendingApproval?: PendingApproval | null;
  remoteId?: string | null;
}
interface TaskCard {
  id: string; title: string; status: "todo" | "in_progress" | "blocked" | "done";
  currentOwnerName?: string | null; stepLabel?: string | null;
  createdAtMs?: number; updatedAtMs?: number;
}
interface GroupChat {
  id: string; name: string; members: { providerId: string; uuid: string }[];
  createdAtMs?: number; messages: Msg[]; workflowMode: string;
  commander?: { providerId: string; uuid: string } | null; taskCards?: TaskCard[];
}
interface Snapshot {
  stateVersion?: number;
  accounts: Account[]; groupChats: GroupChat[];
  directChats: { accountUuid: string; messages: Msg[] }[];
  activeAccount?: { providerId: string; uuid: string } | null;
  settings?: { replyNotificationEnabled?: boolean; replySoundEnabled?: boolean;
    autoApprove?: boolean } | null;
  notice?: string | null;
  accountErrors?: { providerId: string; uuid: string; message: string }[];
}
interface LockState {
  pinSet: boolean; locked: boolean; biometricEnabled: boolean;
  retryAfterSecs?: number; biometricStatus?: string;
}
interface Attachment { name: string; mimeType: string; dataBase64: string;
  size: number; thumb?: string }

/* ---------- state UI ---------- */
type Tab = "beranda" | "akun" | "grup" | "tugas" | "pengaturan";
type Screen =
  | { name: "boot" } | { name: "mulai" } | { name: "terkunci" }
  | { name: Tab }
  | { name: "tambahAkun" } | { name: "editProfil"; uuid: string }
  | { name: "detailAkun"; uuid: string } | { name: "chatPribadi"; uuid: string }
  | { name: "buatGrup" } | { name: "chatGrup"; id: string }
  | { name: "broadcast" } | { name: "skill" }
  | { name: "keamanan" } | { name: "tentang" };

let screen: Screen = { name: "boot" };
let snap: Snapshot | null = null;
let lock: LockState | null = null;
let bootError = "";
// Busy per kunci aksi (mis. "grup:<id>", "kuota", "global"), bukan satu
// flag global: aksi di chat lain tidak memblokir chat ini, dan hanya
// pemilik token yang boleh membersihkan kuncinya.
const busyMap = new Map<string, { label: string; token: number }>();
let busySeq = 0;
const isBusy = (key?: string): boolean =>
  key ? busyMap.has(key) : busyMap.size > 0;
const busyText = (key = "global"): string => busyMap.get(key)?.label ?? "";
let toastText = ""; let toastTimer = 0;
let online = navigator.onLine;
let akunFilter: "semua" | "terhubung" | "belum" = "semua";
let akunCari = "";
let tugasTab: "aktif" | "persetujuan" | "selesai" = "aktif";
let pinEntry = ""; let lockMsg = ""; let lockShake = false; let lockCountdown = 0; let countdownTimer = 0;
const drafts = new Map<string, string>();            // teks input per kunci layar
const draftGen = new Map<string, number>();          // generasi draft chat
const attachMap = new Map<string, Attachment[]>();   // lampiran per kunci chat
// Chip "Ke" = satu sumber kebenaran routing: ALL_TARGET / AUTO_TARGET / uuid.
const mentionTarget = new Map<string, string>();
// Idempotensi: ID hanya dipakai ulang untuk fingerprint payload yang
// persis sama sesudah hasil kirim belum diketahui/gagal.
const pendingSubmission = new Map<string, { fingerprint: string; id: string }>();
interface QueuedSend { kind: "direct" | "grup"; id: string; raw: string;
  text: string; atts: Attachment[]; target: string; subId: string;
  fingerprint: string; gen: number; mode: string; queued: boolean;
  attNames?: string[]; restored?: boolean; preset?: boolean;
  optionKey?: string; failed?: boolean }
// Antrean kirim per chat (boleh lebih dari satu) saat kirim sebelumnya
// masih berjalan; dipersist teks+metadata saja (lampiran tidak bisa).
const sendQueue = new Map<string, QueuedSend[]>();
// Kirim yang timeout: hasil belum diketahui, antrean chat itu ditahan
// sampai snapshot membuktikan pesan diterima backend.
const unknownSend = new Map<string, QueuedSend>();
let lastStateVersion: number | null = null;
const patchedMsgIds = new Map<string, Set<string>>(); // grup -> id pesan hasil patch
let mentionOpenFor = "";                              // kunci chat yang daftar @-nya terbuka
// form profil (tambah/edit)
let formAvatar = ""; let formBg = ""; let formColor = "#3b3fd6";
let formAnimal = ""; let formBgColor = "";
let broadcastSelected = new Set<string>();
let broadcastRun: { at: number; uuids: string[]; prompt: string } | null = null;
let skillAccount = ""; let skillCari = "";
interface SkillRecord { uuid: string; repo: string; repoUrl: string;
  skill: string; status: string; at: number }
const skillRecords = (): SkillRecord[] =>
  lsGet<SkillRecord[]>("mh-skill-v1") ?? [];
const saveSkillRecords = (r: SkillRecord[]): void => { lsSet("mh-skill-v1", r); };
// Fondasi keamanan lokal: semua default mati, tersimpan di perangkat.
interface SecPrefs { remote: boolean; ekstensi: boolean; computerUse: boolean;
  backupAuto: boolean; backupJadwal: string }
const secPrefs = (): SecPrefs => ({ remote: false, ekstensi: false,
  computerUse: false, backupAuto: false, backupJadwal: "harian",
  ...(lsGet<Partial<SecPrefs>>("mh-keamanan-v1") ?? {}) });
const saveSecPrefs = (v: SecPrefs): void => { lsSet("mh-keamanan-v1", v); };
let grupSelected = new Set<string>(); let grupMode = "parallel";
// overlay
type Sheet =
  | { kind: "lampirkan"; chatKey: string }
  | { kind: "buatPin" } | { kind: "matikanKunci" } | { kind: "backup" } | { kind: "pulihkan" }
  | { kind: "tema" } | { kind: "namaPengguna" }
  | { kind: "tambahAnggota"; groupId: string }
  | { kind: "konfirmasi"; judul: string; isi: string; tombol: string;
      busyKey?: string; aksi: () => void }
  | null;
let sheet: Sheet = null;
let sheetError = "";
let sheetBio = true; // checkbox sidik jari di sheet buat PIN
let restoreContent = ""; let restoreFileName = "";
let restorePreview: { exportedAtMs?: number; accounts: number; groups: number;
  directChats: number } | null = null;
const prevAuth = new Map<string, string>();  // deteksi login berhasil
let pendingLoginUuid = "";                   // akun yang baru diminta login
const clickedOptions = new Set<string>();    // "chatKey:msgId" kartu pilihan terkirim
let dismissedNotice = "";                    // isi notice yang sudah ditutup
let queuePersistOk = true;                   // antrean benar-benar tersimpan?
let quotaAutoSynced = false;                 // sinkron kuota otomatis sekali/sesi
let pendingNotifTarget: { kind?: string; accountUuid?: string | null;
  groupId?: string | null } | null = null;   // tujuan notifikasi sebelum unlock

const AVATAR_COLORS = ["#3b3fd6", "#7c3aed", "#12805c", "#d97706", "#db2777", "#0891b2"];
const AVATAR_ANIMALS = ["Kucing", "Anjing", "Jerapah", "Kelinci", "Panda", "Katak"];
const AVATAR_BGS: [string, string][] = [["Biru muda", "#bfdbfe"], ["Krem", "#fde68a"],
  ["Sage", "#bbf7d0"], ["Lilac", "#e9d5ff"], ["Abu", "#d1d5db"]];

/* ---------- persistensi draft & antrean (teks+metadata) ---------- */
// Lampiran (dataBase64) tidak dipersist: terlalu besar untuk
// localStorage dan tidak jujur dijanjikan pulih. Item antrean
// berlampiran pulih sebagai draft teks + nama lampiran untuk
// dilampirkan ulang, bukan terkirim diam-diam tanpa lampiran.
const LS_DRAFT = "mh-draft-chat-v1";
const LS_QUEUE = "mh-antrean-v1";
const LS_TARGET = "mh-target-grup-v1";
function lsSet(key: string, value: unknown): boolean {
  try { localStorage.setItem(key, JSON.stringify(value)); return true; }
  catch { return false; } // penuh: pemanggil wajib jujur ke pengguna
}
function lsGet<T>(key: string): T | null {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) as T : null;
  } catch { return null; }
}
function persistDrafts(): void {
  const out: Record<string, string> = {};
  for (const [k, v] of drafts)
    if (k.startsWith("chat:") && v) out[k] = v.slice(0, 20_000);
  lsSet(LS_DRAFT, out);
}
function persistQueue(): boolean {
  const items = [...sendQueue.values()].flat().map((i) => ({
    kind: i.kind, id: i.id, raw: i.raw, text: i.text, target: i.target,
    subId: i.subId, fingerprint: i.fingerprint, mode: i.mode,
    attNames: i.atts.map((f) => f.name),
  }));
  queuePersistOk = lsSet(LS_QUEUE, items);
  return queuePersistOk;
}
function persistTargets(): void {
  lsSet(LS_TARGET, Object.fromEntries(mentionTarget));
}
function restorePersisted(): { attDropped: number; queuedChats: string[] } {
  const savedDrafts = lsGet<Record<string, string>>(LS_DRAFT) ?? {};
  for (const [k, v] of Object.entries(savedDrafts))
    if (k.startsWith("chat:") && typeof v === "string") drafts.set(k, v);
  const savedTargets = lsGet<Record<string, string>>(LS_TARGET) ?? {};
  for (const [k, v] of Object.entries(savedTargets))
    if (typeof v === "string") mentionTarget.set(k, v);
  let attDropped = 0;
  const queuedChats: string[] = [];
  const savedQueue = lsGet<Record<string, unknown>[]>(LS_QUEUE) ?? [];
  for (const raw of savedQueue) {
    const kind = raw.kind === "grup" ? "grup" : "direct";
    const id = String(raw.id ?? "");
    if (!id) continue;
    const chatKey = kind === "grup" ? `grup:${id}` : `pribadi:${id}`;
    const attNames = Array.isArray(raw.attNames)
      ? raw.attNames.map(String) : [];
    const item: QueuedSend = {
      kind, id, raw: String(raw.raw ?? ""), text: String(raw.text ?? ""),
      atts: [], target: String(raw.target ?? ALL_TARGET),
      subId: String(raw.subId ?? crypto.randomUUID()),
      fingerprint: String(raw.fingerprint ?? ""), gen: 0,
      mode: String(raw.mode ?? ""), queued: true, attNames, restored: true,
    };
    if (attNames.length) {
      // Tidak bisa terkirim utuh: kembalikan sebagai draft.
      attDropped += 1;
      const cur = drafts.get(`chat:${chatKey}`) ?? "";
      drafts.set(`chat:${chatKey}`,
        [item.raw, cur].filter((s) => s.trim()).join("\n"));
      continue;
    }
    sendQueue.set(chatKey, [...(sendQueue.get(chatKey) ?? []), item]);
    if (!queuedChats.includes(chatKey)) queuedChats.push(chatKey);
  }
  persistQueue(); persistDrafts();
  return { attDropped, queuedChats };
}

/* ---------- util ---------- */
const esc = (s: unknown): string =>
  String(s ?? "").replace(/[&<>"']/g, (c) =>
    ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]!));
const safeImg = (u?: string | null): string =>
  u && (u.startsWith("data:image/") || u.startsWith("https://")) ? u : "";
const initial = (name: string): string => (name.trim()[0] ?? "?").toUpperCase();
const fmtTime = (ms?: number): string =>
  ms ? new Date(ms).toLocaleTimeString("id-ID", { hour: "2-digit", minute: "2-digit" }) : "";
const fmtDate = (ms?: number): string =>
  ms ? new Date(ms).toLocaleDateString("id-ID", { day: "numeric", month: "short", year: "numeric" }) : "";
const fmtSize = (n: number): string =>
  n >= 1048576 ? `${(n / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(n / 1024))} KB`;

function errorCode(e: unknown): string {
  const t = e instanceof Error ? e.message : String(e);
  return t.match(/MH-[A-Z]+-[A-Z0-9]+/)?.[0] ?? "MH-UMUM-01";
}
const ERR_MSG: Record<string, string> = {
  "MH-LOCK-01": "Aplikasi terkunci. Buka kunci dulu.",
  "MH-LOCK-02": "PIN salah. Coba lagi.",
  "MH-LOCK-03": "Terlalu banyak percobaan. Tunggu sebentar lalu coba lagi.",
  "MH-LOCK-04": "Verifikasi sidik jari/wajah dibatalkan. Pakai PIN.",
  "MH-LOCK-05": "Sidik jari/wajah terkunci sementara. Pakai PIN.",
  "MH-LOCK-06": "Sidik jari/wajah tidak tersedia di perangkat ini.",
  "MH-LOCK-07": "Data kunci aplikasi rusak atau tidak bisa dibaca. Aplikasi tetap terkunci demi keamanan.",
  "MH-BACKUP-01": "Backup tidak bisa dibuka. Kata sandi salah atau berkas rusak.",
  "MH-BACKUP-02": "Isi backup tidak valid.",
  "MH-LOAD-01": "Backend tidak merespons. Tutup lalu buka lagi aplikasinya.",
  "MH-KIRIM-01": "Pesan belum terkirim. Periksa koneksi lalu coba lagi.",
  "MH-BALAS-01": "Balasan belum bisa dibaca. Ketuk Coba lagi untuk menyinkronkan.",
  "MH-TIMEOUT-01": "Balasan belum diterima sampai batas waktu. Ketuk Coba lagi untuk menyinkronkan.",
  "MH-PARSIAL-01": "Balasan baru sebagian. Ketuk Coba lagi untuk menyinkronkan sisanya.",
  "MH-SESI-01": "Sesi akun berakhir. Masuk lagi untuk melanjutkan.",
  "MH-KUOTA-01": "Kuota belum bisa disinkronkan. Data terakhir tetap ditampilkan.",
  "MH-KUOTA-02": "Belum ada akun terhubung untuk disinkronkan kuotanya.",
  "MH-KUOTA-03": "Sinkronisasi kuota masih berjalan. Tunggu sebentar lalu coba lagi.",
};
const errText = (e: unknown): string => {
  const c = errorCode(e);
  return `${ERR_MSG[c] ?? "Terjadi kesalahan. Coba lagi."} (${c})`;
};
function toast(msg: string): void {
  toastText = msg; render();
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => { toastText = ""; render(); }, 3600);
}
const TIMEOUT = Symbol("timeout");
function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return new Promise<T>((res, rej) => {
    const t = window.setTimeout(() => {
      const e = new Error("MH-LOAD-01") as Error & { [TIMEOUT]?: boolean };
      e[TIMEOUT] = true; rej(e);
    }, ms);
    p.then((v) => { window.clearTimeout(t); res(v); },
           (e) => { window.clearTimeout(t); rej(e); });
  });
}
const isTimeout = (e: unknown): boolean =>
  !!(e as { [TIMEOUT]?: boolean } | null)?.[TIMEOUT];

interface RunOpts {
  key?: string;          // kunci busy (bawaan "global")
  timeoutMs?: number;    // batas invoke (bawaan 45 detik)
  timeoutText?: string;  // pesan khusus bila timeout (mis. kirim pesan)
  onTimeout?: () => void;
}
// Jalankan aksi dengan busy per kunci + timeout. Token pemilik memastikan
// aksi yang selesai belakangan tidak membersihkan busy aksi lain.
async function withBusy<T>(
  label: string, fn: () => Promise<T>, opts: RunOpts = {},
): Promise<T> {
  const key = opts.key ?? "global";
  const token = ++busySeq;
  busyMap.set(key, { label, token }); render();
  try {
    return await withTimeout(fn(), opts.timeoutMs ?? 45_000);
  } finally {
    if (busyMap.get(key)?.token === token) busyMap.delete(key);
    render();
  }
}
async function run<T>(
  label: string, fn: () => Promise<T>, opts: RunOpts = {},
): Promise<T | null> {
  try { return await withBusy(label, fn, opts); }
  catch (e) {
    if (isTimeout(e) && opts.timeoutText) {
      toast(opts.timeoutText); opts.onTimeout?.();
    } else toast(errText(e));
    return null;
  }
}
// Hapus input rahasia (kata sandi/PIN) dari memori + DOM.
function clearSheetSecrets(): void {
  for (const k of [...drafts.keys()])
    if (k.startsWith("sheet:") || k.startsWith("approval:")) drafts.delete(k);
  app.querySelectorAll<HTMLInputElement>('input[type="password"]')
    .forEach((el) => { el.value = ""; });
}
function clearSecrets(): void {
  clearSheetSecrets();
  restoreContent = ""; restoreFileName = ""; restorePreview = null;
  pinEntry = "";
}
// Tutup sheet + hapus input rahasia dari memori.
function closeSheet(): void {
  sheet = null; sheetError = ""; sheetBio = true;
  clearSecrets();
}

/* ---------- tema ---------- */
type ThemeMode = "terang" | "gelap" | "sistem";
const themeMode = (): ThemeMode => {
  const v = localStorage.getItem("mh-tema");
  return v === "terang" || v === "gelap" ? v : "sistem";
};
function applyTheme(): void {
  const m = themeMode();
  const dark = m === "gelap" || (m === "sistem" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  void withTimeout(invoke("set_app_theme",
    { mode: m === "sistem" ? "system" : dark ? "dark" : "light", effectiveDark: dark }),
    5_000).catch(() => undefined);
}
const userName = (): string => (localStorage.getItem("mh-nama-pengguna") ?? "").trim();

matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  if (themeMode() === "sistem") { applyTheme(); render(); }
});

/* ---------- turunan data ---------- */
const accounts = (): Account[] => snap?.accounts ?? [];
const groups = (): GroupChat[] => snap?.groupChats ?? [];
const accountBy = (uuid: string): Account | undefined => accounts().find((a) => a.uuid === uuid);
const label = (a: Account): string => accountLabel(a.alias, a.role, a.accountEmail);
const directMsgs = (uuid: string): Msg[] =>
  snap?.directChats.find((d) => d.accountUuid === uuid)?.messages ?? [];
const WORKING = new Set(["queued", "sending", "streaming", "waiting_approval"]);
// Identitas pengirim: UUID dari payload; bila payload hanya membawa
// nama, nama itu diselesaikan ke UUID akun yang cocok — placeholder
// bernama dan final ber-UUID pengirim yang sama harus satu kunci,
// kalau tidak status "Menyiapkan…" tidak pernah tergantikan.
const senderKey = (m: Msg): string =>
  senderUuidOf(m) ||
  (m.senderName ? accountByName(m.senderName)?.uuid : undefined) ||
  `nama:${m.senderName || ""}`;
function senderAccount(m: Msg): Account | undefined {
  const uuid = senderUuidOf(m);
  if (uuid) return accountBy(uuid);
  return m.senderName ? accountByName(m.senderName) : undefined;
}
// Pesan bekerja yang sudah digantikan balasan final pengirim yang sama
// di ronde yang sama adalah placeholder lama.
function superseded(msgs: Msg[], i: number): boolean {
  return isSuperseded(msgs, i, senderKey);
}
function chatWorking(msgs: Msg[]): boolean {
  return msgs.some((m, i) => WORKING.has(m.status) && !superseded(msgs, i));
}
function isWorking(a: Account): boolean {
  if (chatWorking(directMsgs(a.uuid))) return true;
  return groups().some((g) => g.messages.some((m, i) =>
    WORKING.has(m.status) && !superseded(g.messages, i) &&
    senderKey(m) === a.uuid));
}
function statusOf(a: Account): { label: string; cls: string } {
  if (isWorking(a)) return { label: "Sedang bekerja", cls: "work" };
  if (a.authState === "authenticated") return { label: "Terhubung", cls: "ok" };
  if (a.authState === "logged_out") return { label: "Belum login", cls: "off" };
  return { label: "Status belum diketahui", cls: "warn" };
}
const CJK = /[\u3400-\u9fff]/;
// Teks kuota dari backend/data lama bisa Mandarin/placeholder; terjemahkan
// yang dikenal, buang sisanya — UI tidak pernah menampilkan Mandarin.
function cleanQuotaText(raw?: string | null): string {
  const s = (raw ?? "").trim();
  if (!s) return "";
  if (s.includes("\u6b63\u5728\u540c\u6b65\u989d\u5ea6")) return "Menyinkronkan kuota…";
  if (s.includes("\u989d\u5ea6\u5145\u8db3")) return "Kuota cukup";
  const pct = s.match(/(\d+(?:\.\d+)?)\s*%/)?.[1];
  if (s.includes("\u5df2\u4f7f\u7528") && pct) return `Terpakai ${pct}%`;
  if (s.includes("\u5269\u4f59") && pct) return `Sisa kuota ${pct}%`;
  if (CJK.test(s)) return pct ? `Kuota ${pct}%` : "";
  return s;
}
const cleanLabel = (raw?: string | null): string => cleanQuotaText(raw);
function quotaLabel(a: Account): string {
  // quotaPercent dari backend = sisa kuota (bukan terpakai). Persen
  // tanpa waktu sinkron tidak dinyatakan segar.
  if (a.quotaPercent != null)
    return `Sisa kuota ${clampPercent(a.quotaPercent)}%` +
      (a.quotaSyncedAtMs ? "" : " (waktu sinkron tidak diketahui)");
  const q = cleanQuotaText(a.quotaText);
  // Placeholder loading lama tidak boleh tampil selamanya.
  if (q && q !== "Menyinkronkan kuota…" && q !== "Kuota cukup") return q;
  return "Kuota belum diketahui";
}
const quotaSyncedLabel = (ms?: number | null): string =>
  ms ? `${quotaAgeLabel(ms, Date.now())} (${fmtDate(ms)} pukul ${fmtTime(ms)})`
    : "Waktu sinkron kuota tidak diketahui";
const quotaWarn = (a: Account): boolean =>
  (a.quotaDetail?.planUsedPercent ?? 0) >= 90 ||
  (a.quotaPercent != null && a.quotaPercent <= 10);
function accountError(uuid: string): string {
  const e = snap?.accountErrors?.find((x) => x.uuid === uuid);
  return e ? errText(e.message) : "";
}
function avatarHtml(a: Account, cls = ""): string {
  const img = safeImg(a.profileAvatarUrl) || safeImg(a.avatarUrl);
  const bg = a.avatarColor && /^#[0-9a-fA-F]{3,8}$/.test(a.avatarColor) ? a.avatarColor : AVATAR_COLORS[0];
  return `<span class="avatar ${cls}" style="background:${esc(bg)}" aria-hidden="true">${
    img ? `<img src="${esc(img)}" alt="" />` : esc(initial(a.alias))}</span>`;
}
const logoHtml = (cls = ""): string =>
  `<div class="logo ${cls}" aria-hidden="true"><i></i><i></i></div>`;
const emptyHtml = (icon: IconName, judul: string, isi: string, tombol = ""): string =>
  `<div class="empty card"><div class="big-ico" aria-hidden="true">${ico(icon)}</div><b>${esc(judul)}</b>
   <p class="sub">${esc(isi)}</p>${tombol}</div>`;
const offlineBanner = (): string => online ? "" :
  `<div class="banner warn" role="alert">${ico("wifioff")} Kamu sedang offline. Pesan mungkin gagal terkirim sampai koneksi kembali.</div>`;
// Snapshot.notice tersanitasi, sekali per isi: banner tetap (bukan
// toast berulang tiap render), bisa ditutup, isi baru tampil lagi.
function noticeHtml(): string {
  const raw = snap?.notice ?? "";
  const clean = sanitizeNotice(raw);
  if (!clean || dismissedNotice === raw) return "";
  return `<div class="banner info" role="status"><span class="grow">${esc(clean)}</span>
    <button class="icon-btn plain" data-act="dismiss-notice"
      aria-label="Tutup pemberitahuan">${ico("x")}</button></div>`;
}
const backBtn = (target: string, label = "Kembali"): string =>
  `<button class="icon-btn" data-act="nav" data-arg="${target}" aria-label="${esc(label)}">${ico("back")}</button>`;

/* ---------- layar: boot / mulai / terkunci ---------- */
function bootHtml(): string {
  return `<main class="boot">${logoHtml("sm").replace('class="logo', 'style="filter:invert(.15)" class="logo')}
    <h1>Muse Hub</h1>
    ${bootError
      ? `<div class="banner err" role="alert">${esc(bootError)}</div>
         <button class="btn" data-act="boot-retry">Coba lagi</button>`
      : `<div class="spinner" role="status" aria-label="Memuat"></div>
         <p class="sub">Memuat…</p>
         <div style="width:min(420px,100%)" class="stack"><div class="skel"></div><div class="skel"></div></div>`}
  </main>`;
}
function mulaiHtml(): string {
  return `<main class="hero-screen">${logoHtml()}
    <h1>Muse Hub</h1>
    <p class="sub">Semua akun Muse kamu,<br />dalam satu tempat yang aman di perangkat ini.</p>
    <button class="btn" data-act="mulai">Mulai</button>
    <p class="sub small">Tanpa membuat PIN dulu — kunci aplikasi bisa diaktifkan kapan saja di Pengaturan.</p>
  </main>`;
}
function terkunciHtml(): string {
  const bio = lock?.biometricEnabled && lock?.biometricStatus === "available";
  const dots = Array.from({ length: Math.max(4, pinEntry.length) },
    (_, i) => `<i class="${i < pinEntry.length ? "on" : ""}"></i>`).join("");
  const keys = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "", "0", "hapus"]
    .map((k) => k
      ? `<button data-act="pin-key" data-arg="${k}" aria-label="${k === "hapus" ? "Hapus angka" : `Angka ${k}`}" ${lockCountdown > 0 ? "disabled" : ""}>${k === "hapus" ? ico("backspace") : k}</button>`
      : `<span></span>`).join("");
  return `<main class="hero-screen">${logoHtml()}
    <h1 style="font-size:26px">Muse Hub terkunci</h1>
    <p class="sub">Masukkan PIN aplikasi untuk membuka.</p>
    <div class="pin-dots ${lockShake ? "shake" : ""}" aria-label="PIN terisi ${pinEntry.length} angka">${dots}</div>
    <p class="lock-msg" role="alert">${esc(lockCountdown > 0
      ? `Terlalu banyak percobaan. Tunggu ${lockCountdown} detik. (MH-LOCK-03)` : lockMsg)}</p>
    <div class="keypad">${keys}</div>
    <button class="btn" data-act="pin-buka" ${pinEntry.length < 4 || lockCountdown > 0 || isBusy("pin") ? "disabled" : ""}>
      ${isBusy("pin") ? esc(busyText("pin")) : "Buka"}</button>
    ${bio ? `<button class="btn soft" data-act="pin-bio" ${isBusy("pin") ? "disabled" : ""}>Pakai sidik jari atau wajah</button>` : ""}
  </main>`;
}

/* ---------- navigasi bawah ---------- */
const TABS: { id: Tab; label: string; icon: IconName }[] = [
  { id: "beranda", label: "Beranda", icon: "home" },
  { id: "akun", label: "Akun", icon: "user" },
  { id: "grup", label: "Grup", icon: "message" },
  { id: "tugas", label: "Aktivitas", icon: "list" },
  { id: "pengaturan", label: "Pengaturan", icon: "gear" },
];
const navHtml = (active: Tab): string =>
  `<nav class="bottom-nav" aria-label="Navigasi utama"><div class="inner">${TABS.map((t) =>
    `<button data-act="nav" data-arg="${t.id}" class="${t.id === active ? "on" : ""}"
      aria-current="${t.id === active ? "page" : "false"}">
      <span class="ico" aria-hidden="true">${ico(t.icon)}</span>${t.label}</button>`).join("")}
  </div></nav>`;
const page = (inner: string, tab?: Tab): string =>
  `<main class="page ${tab ? "" : "no-nav"}">${offlineBanner()}${noticeHtml()}${inner}</main>${tab ? navHtml(tab) : ""}`;


/* ---------- kerangka desktop (acuan desain final, >=900px) ----------
   Shell yang sama membungkus semua layar; di lebar mobile chrome
   desktop disembunyikan CSS sehingga Android tidak berubah.
   Fitur belum jadi diparkir nonaktif berlabel Segera, tidak pura-pura
   berfungsi. Proxy ikut diparkir di belakang. */
function desktopActiveTab(): Tab {
  switch (screen.name) {
    case "akun": case "tambahAkun": case "editProfil":
    case "detailAkun": case "chatPribadi": return "akun";
    case "grup": case "buatGrup": case "chatGrup": case "broadcast": return "grup";
    case "tugas": case "skill": return "tugas";
    case "pengaturan": case "keamanan": case "tentang": return "pengaturan";
    default: return "beranda";
  }
}
function desktopSidebarHtml(): string {
  const list = accounts();
  // Panel daftar berubah isi: statistik di Beranda, daftar grup di Grup.
  if (screen.name === "beranda") {
    const bs = berandaSummary(list);
    const today = new Date(); today.setHours(0,0,0,0);
    const t0 = today.getTime();
    const countSince = (msgs: Msg[]) => msgs.filter((m) =>
      m.role === "user" && (m.createdAtMs ?? 0) >= t0).length;
    const chatN = list.reduce((n,a) => n + countSince(directMsgs(a.uuid)), 0);
    const grupN = groups().reduce((n,g) => n + countSince(g.messages), 0);
    return `<aside class="desk-side" aria-label="Statistik">
      <b>Statistik</b>
      <section class="desk-quota" style="margin-top:0"><b>Token</b>
        <p class="muted small">Hari ini: belum diketahui</p>
        <p class="muted small">Minggu ini: belum diketahui</p>
        <p class="muted small">Muse hanya memberi persentase kuota, bukan jumlah token.</p></section>
      <section class="desk-quota" style="margin-top:0"><b>Kuota per akun</b>
        ${list.length ? list.map((a) => `<p class="muted small">${esc(a.alias)} — ${esc(quotaLabel(a))}</p>`).join("")
          : `<p class="muted small">Belum ada akun.</p>`}
        <p class="muted small">Rata-rata sisa ${bs.avg != null ? bs.avg + "%" : "belum diketahui"} (${bs.counted}/${bs.loggedIn} akun login berdata)</p></section>
      <section class="desk-quota" style="margin-top:0"><b>Pesan terkirim hari ini</b>
        <p class="muted small">Chat ${chatN} · Grup ${grupN} · Broadcast belum diketahui</p></section>
      <button class="btn sm" data-act="sync-kuota" ${isBusy("kuota") ? "disabled" : ""}>Sinkronkan kuota</button>
    </aside>`;
  }
  if (screen.name === "grup" || screen.name === "buatGrup" || screen.name === "chatGrup") {
    const gs = groups();
    return `<aside class="desk-side" aria-label="Daftar grup">
      <div class="row"><b class="grow">Grup</b>
        <button class="icon-btn" data-act="nav" data-arg="buatGrup" aria-label="Buat grup">${ico("plus")}</button></div>
      ${gs.length ? `<div class="desk-accts">${gs.map((g) => {
        const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
        const ronde = g.messages.filter((m) => m.role === "user").length;
        return `<button class="desk-acct ${screen.name === "chatGrup" && screen.id === g.id ? "on" : ""}"
          data-act="chat-grup" data-arg="${esc(g.id)}">
          <span class="stack-avatars">${members.slice(0,3).map((a) => avatarHtml(a,"sm")).join("")}</span>
          <span class="grow"><span class="name ellipsis">${esc(g.name)}</span>
          <span class="muted small ellipsis">${members.length} anggota · ${esc(workflowLabel(g.workflowMode))} · Ronde ${ronde}</span></span></button>`;
      }).join("")}</div>`
      : `<div class="desk-empty"><b>Belum ada grup</b>
         <button class="btn sm" data-act="nav" data-arg="buatGrup">${ico("plus")} Buat grup</button></div>`}
    </aside>`;
  }
  const bs = berandaSummary(list);
  const rows = list.map((a) => {
    const st = statusOf(a);
    const pct = a.quotaPercent != null ? clampPercent(a.quotaPercent) : null;
    const act = a.authState === "authenticated" ? "chat-akun" : "detail-akun";
    const active = (screen.name === "chatPribadi" || screen.name === "detailAkun")
      && screen.uuid === a.uuid;
    return `<button class="desk-acct ${active ? "on" : ""}" data-act="${act}"
      data-arg="${esc(a.uuid)}" aria-current="${active ? "page" : "false"}">
      ${avatarHtml(a)}
      <span class="grow"><span class="name ellipsis">${esc(a.alias)}</span>
      <span class="muted small ellipsis">${esc([st.label, a.role].filter(Boolean).join(" · "))}</span>
      ${pct != null ? `<span class="desk-bar" role="img" aria-label="Sisa kuota ${pct}%"><i style="width:${pct}%"></i></span>` : ""}
      <span class="muted small ellipsis">${esc(quotaLabel(a))}</span></span>
      <span class="dot ${st.cls}" aria-hidden="true"></span></button>`;
  }).join("");
  return `<aside class="desk-side" aria-label="Akun dan kuota">
    <div class="row"><b class="grow">Akun</b>
      <button class="icon-btn" data-act="nav" data-arg="tambahAkun"
        aria-label="Tambah akun">${ico("plus")}</button></div>
    ${list.length ? `<div class="desk-accts">${rows}</div>`
      : `<div class="desk-empty"><b>Belum ada akun</b>
         <p class="muted small">Tambahkan akun Muse pertamamu. Sesi tiap akun terpisah dan terenkripsi di perangkat ini.</p>
         <button class="btn sm" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></div>`}
    <section class="desk-quota" aria-label="Ringkasan kuota">
      <div class="row"><b class="grow">Kuota</b>
        <button class="icon-btn plain" data-act="sync-kuota"
          aria-label="Sinkronkan kuota" ${isBusy("kuota") ? "disabled" : ""}>${ico("refresh")}</button></div>
      <p class="muted small">${bs.avg != null
        ? `Rata-rata sisa ${bs.avg}% dari ${bs.counted}/${bs.loggedIn} akun login`
        : "Kuota belum diketahui — belum ada data dari akun login mana pun."}</p>
      ${isBusy("kuota") ? `<p class="muted small">Menyinkronkan kuota…</p>` : ""}
    </section></aside>`;
}
function desktopShellHtml(inner: string): string {
  if (screen.name === "boot" || screen.name === "mulai" || screen.name === "terkunci")
    return inner;
  const active = desktopActiveTab();
  const tema = themeMode();
  const rail = (target: string, icon: IconName, label: string, on = false): string =>
    `<button data-act="nav" data-arg="${target}" class="${on ? "on" : ""}"
      aria-label="${label}" title="${label}" aria-current="${on ? "page" : "false"}">${ico(icon)}</button>`;
  const themeBtn = (mode: ThemeMode, icon: IconName, label: string): string =>
    `<button data-act="pilih-tema" data-arg="${mode}" class="desk-chip ${tema === mode ? "on" : ""}"
      aria-label="Tema ${label}" title="Tema ${label}" aria-pressed="${tema === mode}">${ico(icon)}</button>`;
  return `<div class="desk-shell">
    <header class="desk-top">
      <span class="desk-brand">Muse Hub</span>
      <button class="desk-chip" disabled aria-disabled="true" title="Akun Terhubung — segera">Akun Terhubung <span class="badge">Segera</span></button>
      <button class="desk-chip" disabled aria-disabled="true" title="Proxy belum aktif — segera">Proxy <span class="badge">Segera</span></button>
      <button class="desk-chip" disabled aria-disabled="true" title="Catatan — segera">Catatan <span class="badge">Segera</span></button>
      <span class="grow"></span>
      <button class="desk-chip" disabled aria-disabled="true" title="Perintah Ctrl K — segera">Perintah Ctrl K</button>
      ${themeBtn("terang", "sun", "terang")}${themeBtn("gelap", "moon", "gelap")}${themeBtn("sistem", "monitor", "sistem")}
      <button class="btn sm" data-act="nav" data-arg="tambahAkun">Masuk</button>
    </header>
    <div class="desk-body">
      <nav class="desk-rail" aria-label="Menu utama">
        ${rail("beranda", "home", "Beranda", active === "beranda")}
        ${rail("akun", "message", "Chat", active === "akun")}
        ${rail("grup", "users", "Grup", active === "grup")}
        ${rail("broadcast", "megaphone", "Broadcast", screen.name === "broadcast")}
        ${rail("tugas", "chart", "Aktivitas dan tugas", active === "tugas")}
        <span class="grow"></span>
        ${rail("skill", "grid", "Skill", screen.name === "skill")}
        ${rail("keamanan", "shield", "Keamanan", screen.name === "keamanan")}
        ${rail("pengaturan", "gear", "Pengaturan", active === "pengaturan" && screen.name !== "keamanan")}
      </nav>
      ${desktopSidebarHtml()}
      <div class="desk-main">${inner}</div>
    </div></div>`;
}

/* ---------- Beranda ---------- */
function berandaHtml(): string {
  const list = accounts();
  const bs = berandaSummary(list);
  const avg = bs.avg; const counted = bs.counted;
  const working = list.filter(isWorking).length;
  const approvals = [...list.flatMap((a) => directMsgs(a.uuid)),
    ...groups().flatMap((g) => g.messages)]
    .filter((m) => m.status === "waiting_approval").length;
  const resetLabel = list.map((a) => cleanLabel(a.quotaDetail?.planSubtext))
    .find((x) => x && /reset|berakhir/i.test(x)) ?? "belum diketahui";
  const recent = [...groups().flatMap((g) => g.messages.map((m) => ({ m, where: g.name }))),
    ...list.flatMap((a) => directMsgs(a.uuid).map((m) => ({ m, where: a.alias })))]
    .filter((x) => x.m.createdAtMs).sort((x,y) => (y.m.createdAtMs??0)-(x.m.createdAtMs??0)).slice(0,5);
  const fresh = quotaFreshness(list.map((a) => ({
    percent: a.quotaPercent, syncedAtMs: a.quotaSyncedAtMs })), Date.now());
  const syncing = isBusy("kuota");
  const tanggal = new Date().toLocaleDateString("id-ID",
    { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const aktif = list.slice(0, 6).map((a) => {
    const st = statusOf(a);
    return `<button class="list-item" data-act="detail-akun" data-arg="${esc(a.uuid)}">
      ${avatarHtml(a)}
      <span class="grow"><span class="name ellipsis" style="display:block">${esc(a.alias)}</span>
      <span class="muted small ellipsis" style="display:block">${esc(
        [a.role, quotaLabel(a)].filter(Boolean).join(" · "))}</span></span>
      ${quotaWarn(a) ? `<span class="badge warn">Kuota hampir habis</span>` : ""}
      <span class="dot ${st.cls}" aria-hidden="true"></span>
      <span class="status-txt">${esc(st.label)}</span></button>`;
  }).join("");
  return page(`
    <div class="row"><div class="grow"><h1>Halo</h1><p class="sub">${esc(tanggal)}</p></div>
      <button class="icon-btn" data-act="sync-kuota" aria-label="Sinkronkan kuota" ${syncing ? "disabled" : ""}>${ico("refresh")}</button></div>
    <section class="hero-card" aria-label="Ringkasan kuota">
      <div class="lbl">Penghitung kuota — rata-rata sisa${avg != null
        ? ` dari ${counted}/${bs.loggedIn} akun login` : ""}</div>
      <div class="row" style="gap:18px;align-items:center">
        <div class="quota-ring" role="img" aria-label="${avg != null ? `Masih tersisa ${avg}%` : "Sisa kuota belum diketahui"}"
          style="--pct:${avg ?? 0}"><b>${avg != null ? avg + "%" : "—"}</b><span>masih tersisa</span></div>
        <div class="grow"><div class="lbl">Total token: belum diketahui</div>
        <div class="lbl">Terpakai: belum diketahui</div>
        <div class="lbl">Sisa: ${avg != null ? avg + "% (persentase saja)" : "belum diketahui"}</div></div>
      </div>
      ${avg != null ? `<div class="bar"><i style="width:${avg}%"></i></div>`
        : `<p class="lbl" style="margin:10px 0">Kuota belum diketahui — belum ada data kuota dari akun mana pun.</p>`}
      ${syncing ? `<p class="lbl" style="margin:8px 0 0">Menyinkronkan kuota…</p>`
        : fresh.counted ? `<p class="lbl" style="margin:8px 0 0">${esc(
            fresh.unknownAge
              ? `Umur data ${fresh.unknownAge} akun tidak diketahui`
              : `Data tertua ${quotaAgeLabel(fresh.oldestMs, Date.now())}`)}</p>` : ""}
      <div class="hero-stats">
        <div><b>${list.length}</b><span>akun Muse</span></div>
        <div><b>${groups().length}</b><span>grup</span></div>
        <div><b>${working}</b><span>sedang bekerja</span></div>
      </div>
    </section>
    <section class="card" style="margin-top:16px" aria-label="Info penting">
      <b>Info penting</b>
      <p class="sub small" style="margin-top:8px">Waktu reset kuota: ${esc(resetLabel)}</p>
      <p class="sub small">Rata-rata pemakaian per hari: belum diketahui</p>
      <p class="sub small">Akun yang perlu login: ${bs.needLogin}</p>
      <p class="sub small">Tugas menunggu persetujuan: ${approvals}</p>
      <p class="sub small">Grafik pemakaian 7 hari: belum diketahui — belum ada riwayat pemakaian nyata.</p>
    </section>
    <h2>Aktivitas terbaru</h2>
    ${recent.length ? `<div class="stack">${recent.map(({m,where}) =>
      `<div class="list-item"><span class="grow"><span class="name ellipsis" style="display:block">${esc(where)}</span>
       <span class="muted small ellipsis" style="display:block">${esc(cleanContent(m.content ?? "") || workingLabel(m.status, m.stageLabel))}</span></span>
       <span class="muted small">${esc(fmtDate(m.createdAtMs))} ${esc(fmtTime(m.createdAtMs))}</span></div>`).join("")}</div>`
      : emptyHtml("chart", "Belum ada aktivitas", "Aktivitas chat dan grup akan muncul di sini.")}
    <h2>Akun aktif</h2>
    ${list.length ? `<div class="stack">${aktif}</div>`
      : emptyHtml("user", "Belum ada akun", "Tambahkan akun Muse pertamamu untuk mulai mengobrol.")}
    <div class="actions">
      <button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button>
      <button class="btn soft" data-act="nav" data-arg="buatGrup">${ico("users")} Buat grup</button>
    </div>`, "beranda");
}

/* ---------- Akun ---------- */
function akunHtml(): string {
  const q = akunCari.trim().toLowerCase();
  const list = accounts().filter((a) =>
    (akunFilter === "semua" ||
      (akunFilter === "terhubung" && a.authState === "authenticated") ||
      (akunFilter === "belum" && a.authState !== "authenticated")) &&
    (!q || a.alias.toLowerCase().includes(q) || (a.role ?? "").toLowerCase().includes(q) ||
      (a.accountEmail ?? "").toLowerCase().includes(q)));
  const chip = (id: typeof akunFilter, label: string): string =>
    `<button class="chip ${akunFilter === id ? "on" : ""}" data-act="akun-filter" data-arg="${id}"
      aria-pressed="${akunFilter === id}">${label}</button>`;
  return page(`
    <h1>Akun</h1><p class="sub">${accounts().length} akun Muse tersimpan di perangkat ini.</p>
    <div style="margin-top:16px"><input class="search" type="search" placeholder="Cari akun…"
      data-keep="akun-cari" value="${esc(akunCari)}" aria-label="Cari akun" /></div>
    <div class="chips">${chip("semua", "Semua")}${chip("terhubung", "Terhubung")}${chip("belum", "Belum login")}</div>
    ${accounts().length === 0
      ? emptyHtml("user", "Belum ada akun", "Tambahkan akun Muse pertamamu untuk mulai.",
          `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`)
      : list.length === 0
        ? emptyHtml("search", "Tidak ada yang cocok", "Coba kata kunci atau filter lain.")
        : `<div class="stack">${list.map((a) => {
            const st = statusOf(a); const err = accountError(a.uuid);
            return `<button class="list-item" data-act="detail-akun" data-arg="${esc(a.uuid)}">
              ${avatarHtml(a)}
              <span class="grow"><span class="name ellipsis" style="display:block">${esc(a.alias)}</span>
              <span class="muted small ellipsis" style="display:block">${esc(
                [a.role, a.accountEmail, quotaLabel(a)].filter(Boolean).join(" · "))}</span>
              ${err ? `<span class="small" style="color:var(--danger);display:block">${esc(err)}</span>` : ""}</span>
              ${quotaWarn(a) ? `<span class="badge warn">Kuota hampir habis</span>` : ""}
              <span class="dot ${st.cls}" aria-hidden="true"></span>
              <span class="status-txt">${esc(st.label)}</span></button>`;
          }).join("")}</div>`}
    <p style="margin-top:16px"><button class="btn block" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`,
    "akun");
}

/* ---------- form profil (tambah / edit) ---------- */
function profilFormHtml(mode: "tambah" | "edit", a?: Account): string {
  const nama = drafts.get("profil-nama") ?? a?.alias ?? "";
  const role = drafts.get("profil-role") ?? a?.role ?? "";
  const avatarImg = formAvatar || safeImg(a?.profileAvatarUrl) || safeImg(a?.avatarUrl);
  const bgImg = safeBackgroundUrl(formBg) || safeBackgroundUrl(a?.backgroundUrl);
  return page(`
    <div class="topbar">${backBtn(mode === "edit" && a ? `detail:${a.uuid}` : "akun")}
      <span class="title">${mode === "tambah" ? "Tambah akun" : "Edit profil"}</span></div>
    <div class="profile-head">
      <div class="bg" ${bgImg ? `style="background-image:url(&quot;${esc(bgImg)}&quot;)"` : ""}></div>
      <div class="body">
        <span class="avatar lg" style="background:${esc(formColor)}" aria-hidden="true">
          ${avatarImg ? `<img src="${esc(avatarImg)}" alt="" />` : esc(initial(nama || "?"))}</span>
        <div class="row" style="justify-content:center">
          <button class="btn soft sm" data-act="pilih-gambar" data-arg="avatar">Ganti avatar</button>
          <button class="btn soft sm" data-act="pilih-gambar" data-arg="latar">Ganti latar</button>
        </div>
      </div>
    </div>
    <div class="field"><label for="f-nama">Nama akun</label>
      <input id="f-nama" type="text" data-keep="profil-nama" value="${esc(nama)}"
        placeholder="mis. Nara" maxlength="60" autocomplete="off" /></div>
    <div class="field"><label for="f-role">Peran (bebas)</label>
      <input id="f-role" type="text" data-keep="profil-role" value="${esc(role)}"
        placeholder="mis. Peneliti, Penulis, Editor…" maxlength="60" autocomplete="off" /></div>
    <div class="field"><label>Avatar hewan</label>
      <div class="chips" style="margin:0">${AVATAR_ANIMALS.map((n) =>
        `<button class="chip sm ${formAnimal === n ? "on" : ""}" data-act="pilih-hewan"
          data-arg="${n}" aria-pressed="${formAnimal === n}">${ico("paw")} ${n}</button>`).join("")}</div>
      <p class="hint">Atau unggah sendiri lewat Ganti avatar di atas.</p></div>
    <div class="field"><label>Latar avatar</label>
      <div class="color-row">${AVATAR_BGS.map(([n,c]) =>
        `<button class="swatch ${formBgColor === c ? "on" : ""}" style="background:${c}"
          data-act="pilih-latar-warna" data-arg="${c}" aria-label="Latar ${n}"
          aria-pressed="${formBgColor === c}"></button>`).join("")}</div>
      <p class="hint">Biru muda, krem, sage, lilac, abu — atau unggah sendiri lewat Ganti latar.</p></div>
    <div class="field"><label>Warna akun</label>
      <div class="color-row">${AVATAR_COLORS.map((c) =>
        `<button class="swatch ${formColor === c ? "on" : ""}" style="background:${c}"
          data-act="pilih-warna" data-arg="${c}" aria-label="Warna avatar ${c}"
          aria-pressed="${formColor === c}"></button>`).join("")}</div></div>
    ${mode === "tambah" ? `<div class="card" style="margin-bottom:16px">
      <b>Proxy (opsional)</b>
      <p class="sub small" style="margin-top:6px">Proxy belum aktif — tahap belakang.
      Tombol Tes dan cek IP belum tersedia, tidak ada cek koneksi palsu.</p>
      <div class="row" style="margin-top:10px">
        <button class="btn soft sm" disabled aria-disabled="true">Tes proxy — segera</button>
        <button class="btn soft sm" disabled aria-disabled="true">Cek IP — segera</button></div></div>
    <div class="card" style="margin-bottom:16px">
      <b class="row" style="gap:8px">${ico("lock")} Sesi terpisah</b>
      <p class="sub small" style="margin-top:6px">Setiap akun punya sesi login sendiri yang
      tersimpan terenkripsi di perangkat ini. Akun lain tidak bisa melihat sesinya.</p></div>` : ""}
    <button class="btn block" data-act="${mode === "tambah" ? "simpan-tambah" : "simpan-edit"}"
      data-arg="${esc(a?.uuid ?? "")}" ${isBusy() ? "disabled" : ""}>
      ${busyText() ? esc(busyText()) : mode === "tambah" ? "Login Muse" : "Simpan perubahan"}</button>
    <button class="btn ghost block" style="margin-top:10px" data-act="nav"
      data-arg="${mode === "edit" && a ? `detail:${a.uuid}` : "akun"}">Batal</button>
    <input type="file" id="file-gambar" accept="image/*" hidden aria-hidden="true" />`);
}

/* ---------- detail akun ---------- */
function detailAkunHtml(uuid: string): string {
  const a = accountBy(uuid);
  if (!a) return page(`<div class="topbar">${backBtn("akun")}<span class="title">Akun</span></div>
    ${emptyHtml("user", "Akun tidak ditemukan", "Akun ini mungkin sudah dihapus.")}`);
  const st = statusOf(a); const err = accountError(uuid);
  const bg = safeBackgroundUrl(a.backgroundUrl); const d = a.quotaDetail;
  const quotaRow = (label?: string | null, value?: string | null, sub?: string | null,
                    used?: number | null): string => !label && !value ? "" : `
    <div style="margin-top:12px"><div class="row"><span class="grow"><b>${esc(label ?? "")}</b>
      ${sub ? `<span class="muted small" style="display:block">${esc(sub)}</span>` : ""}</span>
      <b>${esc(value ?? (used != null ? `${clampPercent(used)}% terpakai` : ""))}</b></div>
    ${used != null ? `<div class="bar light"><i style="width:${clampPercent(used)}%"></i></div>` : ""}</div>`;
  return page(`
    <div class="topbar">${backBtn("akun")}<span class="title">Detail akun</span></div>
    <div class="profile-head">
      <div class="bg" ${bg ? `style="background-image:url(&quot;${esc(bg)}&quot;)"` : ""}></div>
      <div class="body">${avatarHtml(a, "lg")}
        <div style="font-size:22px;font-weight:750">${esc(a.alias)}</div>
        <p class="sub">${esc([a.role, a.accountEmail].filter(Boolean).join(" · ") || "Akun Muse")}</p>
        <p style="margin:10px 0 2px"><span class="dot ${st.cls}" style="display:inline-block"></span>
          <span class="status-txt"> ${esc(st.label)}</span></p>
      </div>
    </div>
    ${err ? `<div class="banner err" role="alert">Login bermasalah. ${esc(err)}</div>` : ""}
    ${quotaWarn(a) ? `<div class="banner warn" role="alert">${ico("alert")} Kuota akun ini hampir habis.</div>` : ""}
    <section class="card" aria-label="Sisa kuota"><b>Sisa kuota</b>
      <p class="sub" style="margin-top:4px">${esc(quotaLabel(a))}</p>
      <p class="sub small">${esc(quotaSyncedLabel(a.quotaSyncedAtMs))}</p>
      ${d ? quotaRow(cleanLabel(d.planLabel), cleanLabel(d.planValue), cleanLabel(d.planSubtext), d.planUsedPercent)
           + quotaRow(cleanLabel(d.extraLabel), cleanLabel(d.extraValue), cleanLabel(d.extraSubtext), d.extraUsedPercent) : ""}
    </section>
    <div class="stack" style="margin-top:16px">
      <button class="btn block" data-act="chat-akun" data-arg="${esc(uuid)}">${ico("message")} Buka chat pribadi</button>
      <button class="btn soft block" data-act="login-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>
        ${busyText(`akun:${uuid}`) ? esc(busyText(`akun:${uuid}`))
          : a.authState === "authenticated" ? "Buka Muse" : "Login ulang"}</button>
      <button class="btn ghost block" data-act="edit-akun" data-arg="${esc(uuid)}">${ico("pencil")} Edit profil</button>
      <button class="btn ghost block" data-act="logout-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>Keluar</button>
      <button class="btn danger block" data-act="hapus-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>Hapus akun</button>
    </div>`);
}

/* ---------- chat (pribadi & grup) ---------- */
// Bubble gaya WhatsApp: rapat mengikuti isi, jam kecil kanan bawah,
// ekor di pesan pertama kelompok. Isi kosong saat bekerja = indikator
// mengetik saja, bukan bubble kosong besar.
const cleanContent = (s: string): string =>
  s.replace(/\r\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
interface MsgOpts { group: boolean; retryAct: string; retryArg: string;
  chatKey: string; loginUuid?: string }
// Label opsi approval: keputusan dikenal diterjemahkan; label backend
// berbahasa asing tidak ditampilkan mentah.
function approvalOptionLabel(o: ApprovalOption): string {
  const known: Record<string, string> = {
    allow: "Setujui", allow_once: "Setujui sekali",
    allow_session: "Setujui untuk tugas ini",
    allow_always: "Selalu setujui", deny: "Tolak",
    deny_always: "Selalu tolak", "click:allow": "Lanjutkan",
  };
  if (known[o.decision]) return known[o.decision];
  if (o.label && !CJK.test(o.label)) return o.label;
  return o.decision.replace(/^click:/, "").replace(/_/g, " ") || "Pilih";
}
function approvalHtml(m: Msg, opts: MsgOpts): string {
  const ap = m.pendingApproval;
  if (!ap || m.status !== "waiting_approval") return "";
  const options = ap.options?.length ? ap.options : [
    { label: "Setujui", decision: "allow" },
    { label: "Tolak", decision: "deny", destructive: true },
  ];
  const summary = ap.summary && !CJK.test(ap.summary) ? ap.summary
    : "Akun ini meminta persetujuanmu untuk melanjutkan.";
  const busy = isBusy(`approval:${m.id}`);
  const input = ap.inputMode
    ? opts.group
      ? `<input class="approval-input" type="${ap.inputMode === "password" ? "password" : "text"}"
           data-keep="approval:${esc(m.id)}" autocomplete="off"
           placeholder="${esc(ap.inputPlaceholder && !CJK.test(ap.inputPlaceholder)
             ? ap.inputPlaceholder : "Tulis jawaban (bila diminta)")}"
           value="${esc(drafts.get(`approval:${m.id}`) ?? "")}"
           aria-label="Jawaban untuk persetujuan" />`
      : `<p class="sub small">Permintaan ini butuh input tambahan yang belum didukung di chat pribadi.</p>`
    : "";
  return `<div class="approval-card" role="group" aria-label="Permintaan persetujuan">
    <b>Perlu persetujuanmu</b>
    <p class="sub small" style="margin-top:4px">${esc(summary)}</p>
    ${input}
    <div class="approval-actions">${options.map((o) =>
      `<button class="btn sm ${o.destructive ? "danger" : ""}"
         data-act="${opts.group ? "approval-grup" : "approval-direct"}"
         data-arg="${esc(opts.retryArg)}" data-msg="${esc(m.id)}"
         data-decision="${esc(o.decision)}" ${busy ? "disabled" : ""}>
         ${busy ? "Mengirim…" : esc(approvalOptionLabel(o))}</button>`).join("")}
    </div></div>`;
}
function msgHtml(m: Msg, opts: MsgOpts, msgs: Msg[], idx: number): string {
  const prev = msgs[idx - 1];
  const me = m.role === "user";
  const senderRaw = cleanSystemLabel(m.senderName, me ? "" : "Muse");
  const senderAcc = senderAccount(m);
  const sender = senderAcc ? label(senderAcc) : senderRaw;
  const content = cleanContent(m.content ?? "");
  // Kartu pilihan hanya dari pesan assistant; label dibaca ulang dari
  // snapshot saat klik (bukan atribut), tombol hanya membawa indeks.
  const parsed = me ? { text: content, options: [] as string[] }
    : parseMuseOptions(content);
  const hasAtt = Array.isArray(m.media) && m.media.length > 0;
  const av = !me && opts.group
    ? avatarHtml(senderAcc ?? ({ alias: sender || "?" } as Account), "sm") : "";
  // Bubble masuk kosong (nama+jam saja) tidak pernah ditampilkan:
  // statusnya diwakili bubble bekerja / banner error / kartu approval.
  if (!me && !content && !hasAtt) {
    if (m.status !== "error" && m.status !== "needs_auth")
      return approvalHtml(m, opts);
  }
  const first = !prev || prev.role !== m.role ||
    (opts.group && senderKey(prev) !== senderKey(m));
  const att = hasAtt
    ? `<div class="att">${ico("paperclip")} ${m.media!.length} lampiran</div>` : "";
  // Centang agregat semua balasan setelah pesan ini (sampai pesan user
  // berikutnya): bekerja = jam, ada yang gagal = peringatan, selain itu
  // centang tunggal. Tanpa data dibaca nyata, tidak pernah biru.
  let tick = "";
  if (me) {
    const replies: string[] = [];
    for (let i = idx + 1; i < msgs.length && msgs[i].role !== "user"; i++)
      if (!superseded(msgs, i)) replies.push(msgs[i].status);
    const st = tickState(m.status, replies);
    tick = st === "working" ? ico("clock", "tick-ico")
      : st === "failed" ? ico("alert", "tick-ico")
      : ico("check", "tick-ico");
  }
  const metaText = [fmtTime(m.createdAtMs),
    m.status === "needs_auth" ? "perlu login ulang" : ""]
    .filter(Boolean).join(" \u00b7 ");
  const senderHtml = !me && opts.group && sender && first
    ? `<div class="sender">${esc(sender)}</div>` : "";
  // Balasan yang masih bekerja tapi sudah ada isinya: label tahap kecil
  // di dalam bubble, bukan bubble mengetik terpisah.
  const workHtml = !me && WORKING.has(m.status) && !superseded(msgs, idx)
    ? `<div class="work-label" role="status">${esc(workingLabel(m.status, m.stageLabel))}</div>` : "";
  const bodyHtml = me
    ? `<span class="msg-text">${esc(content)}</span>`
    : `<span class="msg-text md">${renderMarkdown(parsed.text)}</span>`;
  const bubble = `<div class="bubble ${first ? "tail" : ""}">${senderHtml}${att}` +
    `${bodyHtml}${workHtml}` +
    `<span class="meta">${esc(metaText)}${tick}</span></div>`;
  let html = !me && !content && !hasAtt ? ""
    : `<div class="msg-row ${me ? "me" : ""} ${first ? "first" : ""}">${av}${bubble}</div>`;
  if (parsed.options.length) {
    // Kartu lama (sudah ada pesan user sesudahnya), yang sudah
    // diklik, atau chat sedang sibuk/bekerja: tombol nonaktif.
    const stale = msgs.slice(idx + 1).some((n) => n.role === "user");
    const disabled = stale || WORKING.has(m.status) ||
      isBusy(opts.chatKey) ||
      clickedOptions.has(`${opts.chatKey}:${m.id}`);
    html += `<div class="muse-options ${opts.group ? "group" : ""}" role="group" aria-label="Pilihan jawaban">${
      parsed.options.map((label, i) =>
        `<button class="btn sm soft" data-act="muse-option"
           data-arg="${esc(opts.chatKey)}" data-msg="${esc(m.id)}"
           data-idx="${i}" ${disabled ? "disabled" : ""}>${esc(label)}</button>`)
        .join("")}</div>`;
  }
  html += approvalHtml(m, opts);
  if (m.status === "error" || m.status === "needs_auth") {
    // needs_auth memakai UUID pengirim dari payload, bukan tebakan nama.
    const loginUuid = opts.loginUuid || senderUuidOf(m) || senderAcc?.uuid || "";
    const retryBtn = `<button class="btn sm soft" data-act="${opts.retryAct}"
        data-arg="${esc(opts.retryArg)}" data-msg="${esc(m.id)}"
        ${isBusy(opts.chatKey) ? "disabled" : ""}>Coba lagi</button>`;
    // needs_auth: aksi utama Login ulang (alur switch_account yang ada),
    // bukan Coba lagi yang akan gagal dengan cara yang sama.
    const buttons = m.status === "needs_auth" && loginUuid
      ? `<button class="btn sm" data-act="login-akun" data-arg="${esc(loginUuid)}"
           ${isBusy(`akun:${loginUuid}`) ? "disabled" : ""}>Login ulang</button>${retryBtn}`
      : retryBtn;
    html += `<div class="msg-err"><div class="banner err" style="margin:0" role="alert">
      <span class="grow">${m.status === "needs_auth"
        ? "Sesi berakhir, perlu login ulang untuk melanjutkan."
        : (() => { const code = chatErrorCode(m.error ?? "", content !== "");
            // MH-KIRIM-01/MH-STOP-01 berdiri sendiri: jangan awali
            // "belum tersinkron" yang kontradiktif.
            const prefix = code === "MH-KIRIM-01" || code === "MH-STOP-01" ? ""
              : content ? "Balasan belum lengkap. " : "Balasan belum tersinkron. ";
            return `${prefix}${esc(errorText(code))} (${code})`; })()}</span>
      ${buttons}</div></div>`;
  }
  return html;
}
// Bubble bekerja per akun selalu di paling bawah, satu per pengirim,
// termasuk antre/menunggu persetujuan; hilang begitu balasan final
// pengirim itu sudah ada sesudahnya.
function typingHtml(msgs: Msg[], group: boolean): string {
  const seen = new Set<string>(); let html = "";
  msgs.forEach((m, i) => {
    if (m.role === "user" || !WORKING.has(m.status)) return;
    if (m.status === "waiting_approval" && m.pendingApproval) return;
    if (cleanContent(m.content ?? "") !== "" || superseded(msgs, i)) return;
    const senderRaw = cleanSystemLabel(m.senderName, "Muse");
    const key = senderKey(m);
    if (seen.has(key)) return;
    seen.add(key);
    const senderAcc = senderAccount(m);
    const sender = senderAcc ? label(senderAcc) : senderRaw;
    const av = group
      ? avatarHtml(senderAcc ?? ({ alias: sender } as Account), "sm") : "";
    html += `<div class="msg-row first typing-row" role="status">${av}` +
      `<div class="bubble tail">${group && sender
        ? `<div class="sender">${esc(sender)}</div>` : ""}` +
      `<span class="work-label">${esc(workingLabel(m.status, m.stageLabel))}</span>` +
      `<span class="tdots" aria-hidden="true"><i></i><i></i><i></i></span></div></div>`;
  });
  return html;
}
const msgsHtml = (msgs: Msg[], opts: MsgOpts): string =>
  msgs.map((m, i) => msgHtml(m, opts, msgs, i)).join("") +
  typingHtml(msgs, opts.group);
// Pesan bekerja yang masih nyata (bukan placeholder tergantikan).
const workingMsgs = (msgs: Msg[]): Msg[] =>
  msgs.filter((m, i) => m.role !== "user" && WORKING.has(m.status) &&
    !superseded(msgs, i));
// Bilah status ronde: "X berjalan · Y/Z selesai" dari snapshot saja,
// plus tombol Berhenti bila ada yang bekerja.
function roundBarHtml(msgs: Msg[], stopAct: string, stopArg: string,
                      chatKey: string): string {
  const live = msgs.filter((_, i) => !superseded(msgs, i));
  const r = roundProgress(live, senderKey);
  // Selesai pun tetap tampil (mis. 2/2) agar hasil ronde terbaca;
  // tombol Berhenti hanya saat masih ada yang berjalan.
  if (r.working === 0 && r.done === 0 && r.failed === 0) return "";
  const parts: string[] = [];
  if (r.working > 0) parts.push(`${r.working} berjalan`);
  if (r.total > 0) parts.push(`${r.done}/${r.total} selesai ronde ini`);
  if (r.failed > 0) parts.push(`${r.failed} gagal`);
  return `<div class="round-bar" role="status">
    <span class="dot ${r.working > 0 ? "work" : "ok"}" aria-hidden="true"></span>
    <span class="grow">${esc(parts.join(" \u00b7 "))}</span>
    ${r.working > 0 ? `<button class="btn sm soft" data-act="${stopAct}" data-arg="${esc(stopArg)}"
      title="Berhenti menunggu di aplikasi; proses yang sudah terkirim ke server mungkin masih lanjut"
      ${isBusy(chatKey) ? "disabled" : ""}>Berhenti</button>` : ""}</div>`;
}
const accountByName = (name: string): Account | undefined =>
  accounts().find((a) => a.alias === name || label(a) === name);

// Thumbnail hanya dari hasil resize canvas kecil (f.thumb), tidak
// pernah gambar penuh dataBase64 di DOM.
const thumbHtml = (f: Attachment): string =>
  f.thumb && f.thumb.startsWith("data:image/")
    ? `<img class="attach-thumb" alt="" src="${esc(f.thumb)}" />`
    : ico("paperclip");
function composerHtml(chatKey: string, placeholder: string, sendAct: string, sendArg: string,
                      disabled = false): string {
  const atts = attachMap.get(chatKey) ?? [];
  const queuedCount = sendQueue.get(chatKey)?.length ?? 0;
  const sending = isBusy(chatKey);
  return `<div class="composer">
    ${mentionOpenFor === chatKey ? mentionHtml(chatKey) : ""}
    ${queuedCount ? `<p class="queue-note" role="status">${queuedCount} pesan antre — terkirim berurutan setelah pesan sebelumnya. ${queuePersistOk
      ? "Antrean teks tersimpan di perangkat ini."
      : "Penyimpanan HP penuh: antrean hanya ada di sesi ini dan hilang bila aplikasi ditutup."}</p>` : ""}
    ${unknownSend.has(chatKey) ? `<p class="queue-note" role="status">Status kirim pesan sebelumnya belum diketahui — antrean ditahan sampai tersinkron.</p>` : ""}
    ${atts.length ? `<div class="attach-chips">${atts.map((f, i) =>
      `<span class="attach-chip">${thumbHtml(f)} <span class="ellipsis">${esc(f.name)}</span> ${fmtSize(f.size)}
        <button data-act="hapus-lampiran" data-arg="${esc(chatKey)}" data-idx="${i}"
          aria-label="Hapus lampiran ${esc(f.name)}">${ico("x")}</button></span>`).join("")}</div>` : ""}
    <div class="box">
      <button class="icon-btn" data-act="buka-lampirkan" data-arg="${esc(chatKey)}"
        aria-label="Lampirkan" ${disabled ? "disabled" : ""}>${ico("paperclip")}</button>
      <button class="icon-btn" disabled aria-disabled="true"
        aria-label="Mikrofon — segera" title="Mikrofon — segera">${ico("mic")}</button>
      <textarea data-keep="chat:${esc(chatKey)}" rows="1" placeholder="${esc(placeholder)}"
        aria-label="Tulis pesan" ${disabled ? "disabled" : ""}>${esc(drafts.get(`chat:${chatKey}`) ?? "")}</textarea>
      <button class="send-btn" data-act="${sendAct}" data-arg="${esc(sendArg)}"
        aria-label="${sending ? "Antrekan pesan" : "Kirim pesan"}"
        ${disabled ? "disabled" : ""}>${ico("send")}</button>
    </div></div>`;
}
// Picker @ hanya mengatur chip "Ke" (sumber kebenaran routing);
// tidak menyisipkan @Nama ke teks draft.
function mentionHtml(chatKey: string): string {
  const g = groups().find((x) => `grup:${x.id}` === chatKey);
  if (!g) return "";
  const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
  return `<div class="mention-box" role="listbox" aria-label="Pilih tujuan pesan">
    <button data-act="mention-pilih" data-arg="${esc(chatKey)}" data-uuid="${ALL_TARGET}">Semua — semua anggota terhubung</button>
    <button data-act="mention-pilih" data-arg="${esc(chatKey)}" data-uuid="${AUTO_TARGET}">Otomatis — satu akun dipilihkan</button>
    ${members.map((a) => `<button data-act="mention-pilih" data-arg="${esc(chatKey)}"
      data-uuid="${esc(a.uuid)}">${avatarHtml(a, "sm")} ${esc(label(a))}${
        a.authState === "logged_out" ? " (belum login)" : ""}</button>`).join("")}</div>`;
}
const eligibleMembers = (g: GroupChat): Account[] =>
  g.members.map((m) => accountBy(m.uuid)).filter((a): a is Account =>
    !!a && a.authState !== "logged_out" && !accountError(a.uuid));
const memberNames = (g: GroupChat): string[] =>
  g.members.map((m) => accountBy(m.uuid)).filter(Boolean)
    .flatMap((a) => [a!.alias, label(a!)]);

function chatPribadiHtml(uuid: string): string {
  const a = accountBy(uuid);
  if (!a) return page(`<div class="topbar">${backBtn("akun")}<span class="title">Chat</span></div>
    ${emptyHtml("message", "Akun tidak ditemukan", "Akun ini mungkin sudah dihapus.")}`);
  const msgs = directMsgs(uuid); const st = statusOf(a);
  const chatKey = `pribadi:${uuid}`;
  const working = workingMsgs(msgs);
  const stopMsg = working[working.length - 1];
  const today0 = new Date(); today0.setHours(0,0,0,0);
  const todayN = msgs.filter((m) => (m.createdAtMs ?? 0) >= today0.getTime()).length;
  return `<main class="chat-page"><div class="chat-layout"><div class="chat-col">
    <div class="chat-head">${backBtn(`detail:${uuid}`)}${avatarHtml(a, "sm")}
      <div class="grow"><b class="ellipsis" style="display:block">${esc(a.alias)}</b>
      <span class="muted small">${esc([a.role, st.label].filter(Boolean).join(" \u00b7 "))}</span></div>
      <button class="chip sm" disabled aria-disabled="true" title="Obrolan samping — segera">Obrolan samping · Segera</button></div>
    ${online ? "" : `<div style="padding:0 16px">${offlineBanner()}</div>`}
    ${noticeHtml() ? `<div style="padding:10px 12px 0">${noticeHtml()}</div>` : ""}
    ${roundBarHtml(msgs, "stop-direct", stopMsg?.id ?? "", chatKey)}
    <div class="chat-scroll" id="chat-scroll">
      ${msgs.length ? msgsHtml(msgs, { group: false, retryAct: "retry-direct",
          retryArg: uuid, chatKey, loginUuid: uuid })
        : emptyHtml("message", "Belum ada pesan", `Mulai obrolan dengan ${a.alias}.`)}
    </div>
    ${composerHtml(chatKey, "Tulis pesan", "kirim-direct", uuid)}
    </div><aside class="chat-side" aria-label="Panel akun">
      ${avatarHtml(a, "lg")}
      <b>${esc(a.alias)}</b>
      <p class="muted small">${esc([st.label, a.role].filter(Boolean).join(" · "))}</p>
      <div class="chips" style="justify-content:center">
        <span class="chip sm on">Aktivitas</span><span class="chip sm">Keamanan</span>
        <span class="chip sm">Identitas</span><span class="chip sm">Pesan</span></div>
      <p class="muted small">Aktivitas hari ini: ${todayN} pesan</p>
      <p class="muted small">Identitas: ${esc(a.accountEmail ?? "belum diketahui")}</p>
      <p class="muted small">Pesan tersimpan: ${msgs.length}</p>
      <p class="muted small">Sesi terpisah, terenkripsi di perangkat ini.</p>
      <button class="btn soft block" data-act="edit-akun" data-arg="${esc(uuid)}">Edit</button>
      <button class="btn ghost block" data-act="logout-akun" data-arg="${esc(uuid)}">Logout</button>
      <button class="btn danger block" data-act="hapus-akun" data-arg="${esc(uuid)}">Hapus</button>
    </aside></div>
  </main>`;
}

const GRUP_MODES = [
  { id: "parallel", short: "Paralel", label: "Diskusi paralel", desc: "Target terpilih menjawab bersamaan." },
  { id: "review", short: "Review", label: "Review berurutan", desc: "Peserta bergantian meninjau lalu hasil akhir; butuh minimal 2 peserta." },
  { id: "a2a_relay", short: "Estafet", label: "Estafet", desc: "Satu rantai berurutan melewati peserta terpilih." },
  { id: "commander", short: "Komandan", label: "Komandan", desc: "Komandan memimpin dan membagi tugas ke peserta terpilih sebagai pekerja." },
];
function chatGrupHtml(id: string): string {
  const g = groups().find((x) => x.id === id);
  if (!g) return page(`<div class="topbar">${backBtn("grup")}<span class="title">Grup</span></div>
    ${emptyHtml("users", "Grup tidak ditemukan", "Grup ini mungkin sudah dihapus.")}`);
  const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
  const target = mentionTarget.get(id) ?? ALL_TARGET;
  const chatKey = `grup:${id}`;
  const working = workingMsgs(g.messages).length > 0;
  const modeBusy = isBusy(chatKey) || working;
  const targetChip = (uuid: string, text: string): string =>
    `<button class="chip sm ${uuid === target ? "on" : ""}"
      data-act="mention-chip" data-arg="${esc(id)}" data-uuid="${esc(uuid)}"
      aria-pressed="${uuid === target}">${esc(text)}</button>`;
  return `<main class="chat-page">
    <div class="chat-head">${backBtn("grup")}
      <span class="stack-avatars">${members.slice(0, 3).map((a) => avatarHtml(a, "sm")).join("")}</span>
      <div class="grow"><b class="ellipsis" style="display:block">${esc(g.name)}</b>
      <span class="muted small">${members.length} anggota \u00b7 ${esc(workflowLabel(g.workflowMode))} \u00b7 Ronde ${g.messages.filter((m) => m.role === "user").length}</span></div>
      <button class="btn soft sm" data-act="buka-tambah-anggota" data-arg="${esc(id)}">${ico("plus")} Tambah anggota</button>
      <button class="icon-btn plain" data-act="menu-grup" data-arg="${esc(id)}" aria-label="Menu grup">${ico("dots")}</button></div>
    ${online ? "" : `<div style="padding:0 16px">${offlineBanner()}</div>`}
    ${noticeHtml() ? `<div style="padding:10px 12px 0">${noticeHtml()}</div>` : ""}
    ${members.length === 0
      ? `<div style="padding:16px">${emptyHtml("users", "Grup tanpa anggota",
          "Grup ini tidak punya anggota, jadi pesan tidak bisa dikirim. Buat grup baru dengan anggota.")}</div>`
      : `${roundBarHtml(g.messages, "stop-grup", id, chatKey)}
        <div class="chat-scroll" id="chat-scroll">
          ${g.messages.length ? msgsHtml(g.messages, { group: true, retryAct: "retry-grup",
              retryArg: id, chatKey })
            : emptyHtml("message", "Belum ada pesan", "Kirim pesan pertama ke grup ini.")}
        </div>
        <div class="chat-controls">
          <div class="control-row" role="group" aria-label="Mode kerja grup">
            <span class="control-lbl">Mode</span>
            ${GRUP_MODES.map((m) => `<button class="chip sm ${g.workflowMode === m.id ? "on" : ""}"
              data-act="grup-mode-chat" data-arg="${esc(id)}" data-mode="${m.id}"
              aria-pressed="${g.workflowMode === m.id}" ${modeBusy ? "disabled" : ""}>${m.short}</button>`).join("")}
          </div>
          <div class="control-row" role="group" aria-label="Tujuan pesan">
            <span class="control-lbl">Ke</span>
            ${targetChip(ALL_TARGET, "Semua")}${targetChip(AUTO_TARGET, "Otomatis")}
            ${members.map((a) => targetChip(a.uuid,
              label(a) + (a.authState === "logged_out" ? " (belum login)" : ""))).join("")}
          </div>
          <p class="control-hint">${esc(modeHint(g.workflowMode, target,
            eligibleMembers(g).length))}${
            working ? " Mode dikunci selama ronde berjalan." : ""}</p>
        </div>
        ${composerHtml(chatKey, "Tulis pesan\u2026", "kirim-grup", id)}`}
  </main>`;
}

/* ---------- Grup / Buat grup ---------- */
function grupHtml(): string {
  const list = groups();
  return page(`
    <h1>Grup</h1><p class="sub">Obrolan beberapa akun Muse sekaligus.</p>
    <div style="margin-top:18px">
    ${list.length === 0
      ? emptyHtml("users", "Belum ada grup", "Buat grup untuk mengobrol dengan beberapa akun sekaligus.",
          `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="buatGrup">${ico("plus")} Buat grup</button></p>`)
      : `<div class="stack">${list.map((g) => {
          const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
          const last = g.messages[g.messages.length - 1];
          return `<button class="list-item" data-act="chat-grup" data-arg="${esc(g.id)}">
            <span class="stack-avatars">${members.length
              ? members.slice(0, 3).map((a) => avatarHtml(a, "sm")).join("")
              : `<span class="avatar sm" aria-hidden="true">${ico("users")}</span>`}</span>
            <span class="grow"><span class="name ellipsis" style="display:block">${esc(g.name)}</span>
            <span class="muted small ellipsis" style="display:block">${esc(
              last ? last.content : `${members.length} anggota · belum ada pesan`)}</span></span>
            ${last ? `<span class="muted small">${esc(fmtTime(last.createdAtMs))}</span>` : ""}</button>`;
        }).join("")}</div>`}
    </div>
    <p style="margin-top:16px"><button class="btn block" data-act="nav" data-arg="buatGrup">${ico("plus")} Buat grup</button></p>`,
    "grup");
}
function buatGrupHtml(): string {
  if (accounts().length === 0) return page(`
    <div class="topbar">${backBtn("grup")}<span class="title">Buat grup</span></div>
    ${emptyHtml("user", "Belum ada akun", "Grup butuh anggota. Tambahkan akun Muse dulu.",
      `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`)}`);
  return page(`
    <div class="topbar">${backBtn("grup")}<span class="title">Buat grup</span></div>
    <div class="field"><label for="g-nama">Nama grup</label>
      <input id="g-nama" type="text" data-keep="grup-nama" value="${esc(drafts.get("grup-nama") ?? "")}"
        placeholder="mis. Tim Riset" maxlength="32" autocomplete="off" /></div>
    <div class="field"><label>Anggota (${grupSelected.size} dipilih)</label>
      <div class="stack">${accounts().map((a) => {
        const on = grupSelected.has(a.uuid);
        return `<button class="check-row" data-act="grup-anggota" data-arg="${esc(a.uuid)}"
          aria-pressed="${on}">${avatarHtml(a, "sm")}
          <span class="grow"><b class="ellipsis" style="display:block">${esc(a.alias)}</b>
          <span class="muted small">${esc(a.role ?? statusOf(a).label)}</span></span>
          <span class="tick ${on ? "on" : ""}" aria-hidden="true">${on ? ico("check") : ""}</span></button>`;
      }).join("")}</div></div>
    <div class="field"><label>Mode kerja</label>
      <div class="stack">${GRUP_MODES.map((m) => `
        <button class="radio-row" data-act="grup-mode" data-arg="${m.id}" aria-pressed="${grupMode === m.id}">
          <span class="tick round ${grupMode === m.id ? "on" : ""}" aria-hidden="true">${grupMode === m.id ? ico("check") : ""}</span>
          <span class="grow"><b>${esc(m.label)}</b>
          <span class="muted small" style="display:block">${esc(m.desc)}</span></span></button>`).join("")}
      </div></div>
    <button class="btn block" data-act="simpan-grup" ${isBusy() ? "disabled" : ""}>
      ${busyText() ? esc(busyText()) : "Buat grup"}</button>`);
}

/* ---------- Tugas ---------- */
const TASK_STATUS: Record<string, { label: string; cls: string }> = {
  todo: { label: "Belum mulai", cls: "" },
  in_progress: { label: "Sedang dikerjakan", cls: "warn" },
  blocked: { label: "Terhambat", cls: "err" },
  done: { label: "Selesai", cls: "ok" },
};
function tugasHtml(): string {
  interface Item { cls: string; title: string; sub: string; at: number;
    act: string; arg: string; badge: string; badgeCls: string }
  const items: Item[] = [];
  for (const g of groups()) {
    for (const t of g.taskCards ?? []) {
      const st = TASK_STATUS[t.status] ?? TASK_STATUS.todo;
      items.push({ cls: activityClass(t.status), title: t.title,
        sub: [g.name, t.currentOwnerName ? cleanSystemLabel(t.currentOwnerName, "Anggota grup") : ""]
          .filter(Boolean).join(" · "), at: t.updatedAtMs ?? 0,
        act: "chat-grup", arg: g.id, badge: st.label, badgeCls: st.cls });
    }
    for (const m of g.messages) {
      if (m.status === "waiting_approval")
        items.push({ cls: "persetujuan", title: "Menunggu persetujuanmu",
          sub: g.name, at: m.createdAtMs ?? 0, act: "chat-grup", arg: g.id,
          badge: "Persetujuan", badgeCls: "warn" });
      else if (WORKING.has(m.status))
        items.push({ cls: "aktif", title: workingLabel(m.status, m.stageLabel),
          sub: g.name, at: m.createdAtMs ?? 0, act: "chat-grup", arg: g.id,
          badge: "Aktif", badgeCls: "warn" });
    }
  }
  for (const a of accounts()) for (const m of directMsgs(a.uuid)) {
    if (m.status === "waiting_approval")
      items.push({ cls: "persetujuan", title: "Menunggu persetujuanmu",
        sub: a.alias, at: m.createdAtMs ?? 0, act: "chat-akun", arg: a.uuid,
        badge: "Persetujuan", badgeCls: "warn" });
    else if (WORKING.has(m.status))
      items.push({ cls: "aktif", title: workingLabel(m.status, m.stageLabel),
        sub: a.alias, at: m.createdAtMs ?? 0, act: "chat-akun", arg: a.uuid,
        badge: "Aktif", badgeCls: "warn" });
  }
  items.sort((x,y) => y.at - x.at);
  const list = items.filter((i) => i.cls === tugasTab);
  const tab = (id: typeof tugasTab, label: string) =>
    `<button class="chip ${tugasTab === id ? "on" : ""}" data-act="tugas-tab" data-arg="${id}"
      aria-pressed="${tugasTab === id}">${label} (${items.filter((i) => i.cls === id).length})</button>`;
  return page(`
    <h1>Aktivitas</h1><p class="sub">Tugas dan permintaan dari semua akun dan grup.</p>
    <div class="chips">${tab("aktif","Aktif")}${tab("persetujuan","Menunggu persetujuan")}${tab("selesai","Selesai")}</div>
    ${list.length === 0
      ? emptyHtml("list", "Tidak ada di sini",
          tugasTab === "persetujuan" ? "Tidak ada yang menunggu persetujuanmu."
          : tugasTab === "aktif" ? "Tidak ada tugas aktif saat ini."
          : "Tugas yang selesai akan muncul di sini.")
      : `<div class="stack">${list.map((i) =>
          `<button class="list-item" data-act="${i.act}" data-arg="${esc(i.arg)}">
            <span class="grow"><span class="name" style="display:block">${esc(i.title)}</span>
            <span class="muted small" style="display:block">${esc(i.sub)}</span>
            <span class="muted small">${esc(fmtDate(i.at))} ${esc(fmtTime(i.at))}</span></span>
            <span class="badge ${i.badgeCls}">${esc(i.badge)}</span></button>`).join("")}</div>`}`,
    "tugas");
}


/* ---------- Broadcast ---------- */
function broadcastHtml(): string {
  const list = accounts().filter((a) => a.authState === "authenticated");
  const run = broadcastRun;
  const col = (uuid: string): string => {
    const a = accountBy(uuid); if (!a || !run) return "";
    const msgs = directMsgs(uuid).filter((m) => (m.createdAtMs ?? 0) >= run.at - 5000);
    const reply = [...msgs].reverse().find((m) => m.role !== "user");
    const body = !reply ? `<p class="muted small">Menunggu jawaban…</p>`
      : WORKING.has(reply.status) && !cleanContent(reply.content ?? "")
        ? `<p class="work-label" role="status">${esc(workingLabel(reply.status, reply.stageLabel))}</p>`
      : reply.status === "error" || reply.status === "needs_auth"
        ? `<p class="small" style="color:var(--danger)">${esc(errorText(chatErrorCode(reply.error ?? "", false)))}</p>`
      : `<div class="msg-text md">${renderMarkdown(parseMuseOptions(cleanContent(reply.content ?? "")).text)}</div>`;
    return `<section class="card broadcast-col"><div class="row">${avatarHtml(a,"sm")}
      <b class="grow ellipsis">${esc(a.alias)}</b>
      <span class="badge">${reply ? esc(reply.status === "waiting_approval" ? "Persetujuan" : WORKING.has(reply.status) ? "Berjalan" : reply.status === "error" ? "Gagal" : "Selesai") : "Menunggu"}</span></div>
      <div style="margin-top:10px">${body}</div>
      <button class="btn soft sm" style="margin-top:10px" data-act="chat-akun" data-arg="${esc(uuid)}">Buka chat</button></section>`;
  };
  return page(`
    <h1>Broadcast</h1><p class="sub">Satu prompt ke beberapa akun, jawaban berdampingan.</p>
    ${list.length === 0 ? emptyHtml("megaphone", "Belum ada akun terhubung",
        "Login minimal satu akun cadangan untuk broadcast.",
        `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`)
    : `<div class="field" style="margin-top:16px"><label>Pilih akun (${broadcastSelected.size} dipilih)</label>
      <div class="stack">${list.map((a) => {
        const on = broadcastSelected.has(a.uuid);
        return `<button class="check-row" data-act="broadcast-akun" data-arg="${esc(a.uuid)}" aria-pressed="${on}">
          ${avatarHtml(a,"sm")}<span class="grow"><b class="ellipsis" style="display:block">${esc(a.alias)}</b>
          <span class="muted small">${esc([a.role, quotaLabel(a)].filter(Boolean).join(" · "))}</span></span>
          <span class="tick ${on ? "on" : ""}" aria-hidden="true">${on ? ico("check") : ""}</span></button>`;
      }).join("")}</div></div>
    <div class="field"><label for="bc-prompt">Prompt</label>
      <textarea id="bc-prompt" data-keep="broadcast-prompt" rows="3"
        placeholder="Tulis satu prompt untuk semua akun terpilih">${esc(drafts.get("broadcast-prompt") ?? "")}</textarea></div>
    <button class="btn block" data-act="kirim-broadcast" ${isBusy("broadcast") ? "disabled" : ""}>
      ${isBusy("broadcast") ? esc(busyText("broadcast")) : "Kirim broadcast"}</button>
    ${run ? `<h2>Jawaban</h2><p class="sub small">Prompt: ${esc(run.prompt)}</p>
      <div class="broadcast-grid">${run.uuids.map(col).join("")}</div>` : ""}`}`,
    "grup");
}

/* ---------- Skill ---------- */
function skillHtml(): string {
  const list = accounts().filter((a) => a.authState === "authenticated");
  const target = list.find((a) => a.uuid === skillAccount) ?? list[0];
  const q = skillCari.trim().toLowerCase();
  const records = skillRecords().filter((r) =>
    !q || r.repo.toLowerCase().includes(q) || r.skill.toLowerCase().includes(q));
  return page(`
    <h1>Skill</h1><p class="sub">Pasang skill per repo GitHub lewat chat akun tujuan.
    Skill dari GitHub dibuat orang lain — baca isi repo sebelum memasang.</p>
    <div style="margin:16px 0"><input class="search" type="search" placeholder="Cari skill atau repo…"
      data-keep="skill-cari" value="${esc(skillCari)}" aria-label="Cari skill" /></div>
    ${list.length === 0 ? emptyHtml("grid", "Belum ada akun terhubung",
        "Login akun cadangan dulu untuk memasang skill lewat chatnya.")
    : `<div class="field"><label>Akun tujuan</label>
      <div class="chips" style="margin:0">${list.map((a) =>
        `<button class="chip sm ${target?.uuid === a.uuid ? "on" : ""}" data-act="skill-akun"
          data-arg="${esc(a.uuid)}" aria-pressed="${target?.uuid === a.uuid}">${esc(a.alias)}</button>`).join("")}</div></div>
    <div class="field"><label for="sk-repo">Link repo GitHub</label>
      <input id="sk-repo" type="text" data-keep="skill-repo" autocomplete="off"
        placeholder="https://github.com/pemilik/repo" value="${esc(drafts.get("skill-repo") ?? "")}" /></div>
    <div class="field"><label for="sk-nama">Nama skill</label>
      <input id="sk-nama" type="text" data-keep="skill-nama" autocomplete="off"
        placeholder="mis. ponytail" value="${esc(drafts.get("skill-nama") ?? "")}" /></div>
    <button class="btn block" data-act="pasang-skill" ${isBusy("skill") ? "disabled" : ""}>
      ${isBusy("skill") ? esc(busyText("skill")) : "Pasang skill ini"}</button>
    <p class="sub small" style="margin-top:8px">Tombol ini membuka chat akun tujuan dan
      mengirim link repo + “pasang skill ini”. Status di bawah adalah catatan lokal
      permintaan, bukan bukti skill terpasang di server.</p>`}
    <h2>Catatan skill</h2>
    ${records.length === 0 ? emptyHtml("grid", "Belum ada catatan skill",
        q ? "Tidak ada yang cocok dengan pencarian." : "Skill yang kamu minta pasang akan tercatat di sini.")
    : `<div class="stack">${records.map((r, i) => {
        const a = accountBy(r.uuid);
        return `<div class="list-item">${a ? avatarHtml(a,"sm") : ""}
          <span class="grow"><span class="name ellipsis" style="display:block">${esc(r.skill)}</span>
          <span class="muted small ellipsis" style="display:block">${esc(r.repo)} · ${esc(a?.alias ?? "akun terhapus")} · ${esc(fmtDate(r.at))}</span></span>
          <span class="badge ${r.status === "Diminta hapus" ? "warn" : "ok"}">${esc(r.status)}</span>
          ${r.status !== "Diminta hapus" ? `<button class="btn danger sm" data-act="hapus-skill" data-arg="${i}">Hapus</button>` : ""}
        </div>`; }).join("")}</div>`}`,
    "tugas");
}

/* ---------- Pengaturan / Keamanan / Tentang ---------- */
const menuRow = (icon: IconName, name: string, sub: string, act: string, arg = "",
                 extra = ""): string =>
  `<button class="menu-row" data-act="${act}" data-arg="${esc(arg)}">
     <span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
     <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
     <span class="muted small">${esc(sub)}</span></span>${extra || `<span class="chev" aria-hidden="true">${ico("chevron")}</span>`}</button>`;
const switchHtml = (on: boolean, act: string, label: string): string =>
  `<span class="switch ${on ? "on" : ""}" role="switch" aria-checked="${on}" aria-label="${esc(label)}"
     data-act="${act}" tabindex="0"><i></i></span>`;

function pengaturanHtml(): string {
  const notif = snap?.settings?.replyNotificationEnabled ?? true;
  const autoApprove = snap?.settings?.autoApprove ?? false;
  const tema = themeMode();
  const temaLabel = tema === "terang" ? "Terang" : tema === "gelap" ? "Gelap" : "Sistem";
  const kunciOn = lock?.pinSet ?? false;
  const bioAvail = lock?.biometricStatus === "available";
  return page(`
    <h1>Pengaturan</h1>
    <div style="margin-top:18px">
    <div class="menu-group">
      ${menuRow("globe", "Bahasa", "Indonesia", "noop", "", `<span class="badge">Aktif</span>`)}
      ${menuRow("user", "Nama pengguna", userName() || "Belum diatur — sapaan generik", "buka-nama")}
      ${menuRow("moon", "Tema", temaLabel, "buka-tema")}
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("bell")}</span>
        <span class="grow"><span class="name" style="display:block">Notifikasi</span>
        <span class="muted small">Beri tahu saat ada balasan. Izin sistem HP terpisah:
        bila ditolak di pengaturan perangkat, notifikasi tidak tampil walau saklar ini aktif.</span></span>
        ${switchHtml(notif, "toggle-notif", "Notifikasi balasan")}</div>
      ${notif ? menuRow("bell", "Kirim notifikasi uji",
        "Meminta izin sistem bila belum diberikan, lalu menampilkan notifikasi uji",
        "uji-notif") : ""}
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("checkcheck")}</span>
        <span class="grow"><span class="name" style="display:block">Setujui otomatis</span>
        <span class="muted small">Permintaan persetujuan biasa dari Muse disetujui
        tanpa bertanya dulu. Permintaan yang ditandai berbahaya tetap
        meminta persetujuanmu. Matikan bila ingin memeriksa sendiri.</span></span>
        ${switchHtml(autoApprove, "toggle-auto-approve", "Setujui otomatis")}</div>
    </div>
    <div class="menu-group">
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("lock")}</span>
        <span class="grow"><span class="name" style="display:block">Kunci aplikasi</span>
        <span class="muted small">${kunciOn ? "Aktif — PIN diminta saat aplikasi dibuka" : "Mati — aplikasi langsung terbuka"}</span></span>
        ${switchHtml(kunciOn, "toggle-kunci", "Kunci aplikasi")}</div>
      ${kunciOn && bioAvail ? `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("fingerprint")}</span>
        <span class="grow"><span class="name" style="display:block">Sidik jari / wajah</span>
        <span class="muted small">Buka kunci tanpa mengetik PIN</span></span>
        ${switchHtml(lock?.biometricEnabled ?? false, "toggle-bio", "Sidik jari atau wajah")}</div>` : ""}
      ${kunciOn ? menuRow("key", "Kunci sekarang", "Kunci aplikasi saat ini juga", "kunci-sekarang") : ""}
      ${menuRow("backup", "Backup terenkripsi", "Simpan salinan data (tanpa sesi login)", "buka-backup")}
      ${menuRow("refresh", "Restore backup", "Pulihkan dari berkas backup terenkripsi", "buka-pulihkan")}
      ${menuRow("list", "Riwayat cadangan", "Belum diketahui — riwayat backup belum dicatat aplikasi", "noop", "", `<span class="badge">Segera</span>`)}
      ${menuRow("globe", "Proxy", "Belum aktif — tahap belakang", "noop", "", `<span class="badge">Segera</span>`)}
      ${menuRow("shield", "Privasi dan keamanan", "Data tersimpan terenkripsi di perangkat ini", "nav", "keamanan")}
    </div>
    <div class="menu-group">
      ${menuRow("info", "Tentang aplikasi", `Versi ${APP_VERSION}`, "nav", "tentang")}
    </div>
    <p class="muted small" style="padding:0 4px">Sesi login dan riwayat tetap tersimpan terenkripsi
      di perangkat ini, baik kunci aplikasi aktif maupun tidak. Kunci aplikasi hanya menambah lapisan
      PIN/sidik jari saat membuka Muse Hub.</p>
    </div>`, "pengaturan");
}

function secRowsHtml(): string {
  const p = secPrefs();
  const srow = (icon: IconName, name: string, sub: string, on: boolean, act: string) =>
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
      <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
      <span class="muted small">${esc(sub)}</span></span>
      ${switchHtml(on, act, name)}</div>`;
  return [
    srow("globe", "Remote", p.remote
      ? "Saklar fondasi aktif — akses jauh belum tersedia, belum ada yang bisa masuk."
      : "Mati. Akses dari jauh belum tersedia.", p.remote, "toggle-remote"),
    srow("grid", "Ekstensi browser", p.ekstensi
      ? "Saklar fondasi aktif — ekstensi belum tersedia, izin seminimal mungkin nanti."
      : "Mati. Ekstensi browser buatan sendiri belum tersedia.", p.ekstensi, "toggle-ekstensi"),
    srow("monitor", "Computer use", p.computerUse
      ? "Fondasi aktif — pengendalian komputer belum tersedia. Setiap aksi nanti wajib persetujuanmu."
      : "Mati. Buatan sendiri, setiap aksi wajib persetujuanmu.", p.computerUse, "toggle-computer"),
    srow("backup", "Backup otomatis", p.backupAuto
      ? `Jadwal ${p.backupJadwal} tersimpan — backup otomatis belum berjalan, pakai Backup terenkripsi manual.`
      : "Mati. Backup terenkripsi manual tersedia di Pengaturan.", p.backupAuto, "toggle-backup-auto"),
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("clock")}</span>
      <span class="grow"><span class="name" style="display:block">Jadwal backup otomatis</span>
      <span class="muted small">${esc(p.backupJadwal)}</span></span>
      <button class="chip sm ${p.backupJadwal === "harian" ? "on" : ""}" data-act="jadwal-backup" data-arg="harian">Harian</button>
      <button class="chip sm ${p.backupJadwal === "mingguan" ? "on" : ""}" data-act="jadwal-backup" data-arg="mingguan">Mingguan</button></div>`,
  ].join("");
}
function keamananHtml(): string {
  // Status izin sistem tidak bisa dibaca jujur dari WebView; jangan
  // mengarang "Diizinkan" dari Notification.permission.
  const notifStatus = "Diatur di perangkat";
  const row = (icon: IconName, name: string, sub: string, status: string): string =>
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
      <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
      <span class="muted small">${esc(sub)}</span></span>
      <span class="badge">${esc(status)}</span></div>`;
  return page(`
    <div class="topbar">${backBtn("pengaturan")}<span class="title">Privasi dan keamanan</span></div>
    <section class="hero-card" style="margin-top:0">
      <div style="font-size:22px;font-weight:750">Datamu tetap di perangkat ini</div>
      <p class="lbl" style="margin-top:8px;line-height:1.55">Sesi login dan riwayat tersimpan
        terenkripsi di perangkat ini. Pesan yang kamu kirim diteruskan ke Muse.</p>
    </section>
    <h2>Yang tidak ada di Muse Hub</h2>
    <div class="menu-group">
      ${row("chart", "Telemetri", "Tidak ada pelacakan pemakaian", "Tidak ada")}
      ${row("cloud", "Sinkronisasi cloud penulis", "Data tidak disalin ke server penulis", "Tidak ada")}
      ${row("monitor", "Akses dari jauh", "Fondasi di bawah, mati secara bawaan", "Mati")}
    </div>
    <h2>Izin aplikasi</h2>
    <div class="menu-group">
      ${row("globe", "Internet", "Untuk meneruskan pesan ke Muse", online ? "Terhubung" : "Tidak terhubung")}
      ${row("camera", "Kamera & mikrofon", "Hanya saat kamu melampirkan foto", "Diminta saat dipakai")}
      ${row("bell", "Notifikasi", "Periksa di Pengaturan perangkat > Aplikasi > Muse Hub > Notifikasi", notifStatus)}
      ${row("fingerprint", "Sidik jari / wajah", "Untuk membuka kunci aplikasi",
        lock?.biometricStatus === "available" ? "Tersedia" : "Tidak tersedia")}
      ${row("monitor", "Screenshot", "Tangkapan layar diizinkan di aplikasi ini. " +
        "Isi chat bisa ikut tertangkap — hati-hati saat membagikannya", "Diizinkan")}
    </div>
    <h2>Fondasi (semua mati secara bawaan)</h2>
    <div class="menu-group">${secRowsHtml()}</div>
    <h2>Ketentuan privasi dan keamanan (draf)</h2>
    <section class="card"><ol style="margin:0;padding-left:20px;line-height:1.7">
      <li>Akun, chat, dan pengaturan disimpan di perangkat ini.</li>
      <li>Remote mati secara bawaan. Nyalakan hanya di jaringan yang dipercaya.</li>
      <li>File backup dienkripsi. Simpan kata sandinya baik-baik.</li>
      <li>Pesan chat dan cek IP tetap lewat internet ke layanan terkait.</li>
      <li>Skill dari GitHub dibuat orang lain. Baca isi repo sebelum memasang.</li>
      <li>Ekstensi browser mati secara bawaan.</li></ol></section>`);
}
function tentangHtml(): string {
  return page(`
    <div class="topbar">${backBtn("pengaturan")}<span class="title">Tentang aplikasi</span></div>
    <div class="card" style="text-align:center;padding:28px 18px">
      <div style="background:var(--navy);border-radius:20px;padding:20px 0 14px;margin-bottom:16px">${logoHtml("sm")}</div>
      <div style="font-size:22px;font-weight:750">Muse Hub</div>
      <p class="sub">Versi ${APP_VERSION}</p>
      <p class="sub" style="margin-top:12px;line-height:1.55">Semua akun Muse kamu dalam satu
        tempat, dengan sesi dan riwayat terenkripsi di perangkat ini.</p>
    </div>
    <div class="menu-group" style="margin-top:14px">
      ${menuRow("file", "Lisensi", "Apache-2.0", "noop", "", "<span></span>")}
      ${menuRow("heart", "Atribusi", "Berdasarkan proyek open source multi-agent-account-manager (Apache-2.0)", "noop", "", "<span></span>")}
    </div>`);
}

/* ---------- bottom sheet ---------- */
function sheetHtml(): string {
  if (!sheet) return "";
  let body = "";
  if (sheet.kind === "lampirkan") {
    body = `<h2>Lampirkan</h2><p class="sub">Maksimal ${MAX_ATTACHMENTS} berkas, total 20 MB.</p>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="kamera">${ico("camera")} Kamera</button>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="gambar">${ico("image")} Gambar</button>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="file">${ico("file")} File</button>
      <button class="sheet-opt" data-act="tutup-sheet" style="justify-content:center">Batal</button>
      <input type="file" id="file-lampiran" multiple hidden aria-hidden="true" />`;
  } else if (sheet.kind === "konfirmasi") {
    body = `<h2>${esc(sheet.judul)}</h2><p class="sub" style="line-height:1.55">${esc(sheet.isi)}</p>
      <button class="btn danger block" style="margin-top:18px" data-act="konfirmasi-ya"
        ${isBusy(sheet.busyKey ?? "global") ? "disabled" : ""}>
        ${busyText(sheet.busyKey ?? "global") ? esc(busyText(sheet.busyKey ?? "global")) : esc(sheet.tombol)}</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "tambahAnggota") {
    const gid = sheet.groupId;
    const g = groups().find((x) => x.id === gid);
    const memberIds = new Set(g?.members.map((m) => m.uuid) ?? []);
    const candidates = accounts().filter((a) => !memberIds.has(a.uuid));
    body = `<h2>Tambah anggota</h2>
      <p class="sub">Pilih akun untuk ditambahkan ke ${esc(g?.name ?? "grup")}.</p>
      ${candidates.length === 0 ? `<p class="sub" style="margin-top:14px">Semua akun sudah jadi anggota.</p>`
        : candidates.map((a) => `<button class="sheet-opt" data-act="tambah-anggota"
            data-arg="${esc(gid)}" data-uuid="${esc(a.uuid)}">
            ${avatarHtml(a,"sm")}<span class="grow">${esc(a.alias)}</span>
            <span class="muted small">${esc(a.role ?? statusOf(a).label)}</span></button>`).join("")}
      <button class="btn ghost block" style="margin-top:14px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "namaPengguna") {
    body = `<h2>Nama pengguna</h2>
      <p class="sub">Dipakai untuk sapaan di Beranda. Kosongkan untuk sapaan generik.</p>
      <div class="field" style="margin-top:16px"><label for="s-nama">Nama</label>
        <input id="s-nama" type="text" autocomplete="name" maxlength="40" data-keep="sheet:s-nama"
          placeholder="Nama kamu" value="${esc(drafts.get("sheet:s-nama") ?? userName())}" /></div>
      <button class="btn block" data-act="simpan-nama">Simpan</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "tema") {
    const m = themeMode();
    const opt = (id: ThemeMode, icon: IconName, label: string): string =>
      `<button class="sheet-opt" data-act="pilih-tema" data-arg="${id}" aria-pressed="${m === id}">
        ${ico(icon)}<span class="grow">${label}</span>${m === id ? ico("check") : ""}</button>`;
    body = `<h2>Tema</h2>${opt("terang", "sun", "Terang")}${opt("gelap", "moon", "Gelap")}${opt("sistem", "phone", "Ikuti sistem")}`;
  } else if (sheet.kind === "buatPin") {
    const bio = lock?.biometricStatus === "available";
    body = `<h2>Buat PIN aplikasi</h2>
      <p class="sub">PIN 4–12 angka, diminta setiap Muse Hub dibuka.</p>
      <div class="field" style="margin-top:16px"><label for="s-pin">PIN baru</label>
        <input id="s-pin" type="password" inputmode="numeric" autocomplete="off" maxlength="12"
          data-keep="sheet:s-pin" value="${esc(drafts.get("sheet:s-pin") ?? "")}" /></div>
      <div class="field"><label for="s-pin2">Ulangi PIN</label>
        <input id="s-pin2" type="password" inputmode="numeric" autocomplete="off" maxlength="12"
          data-keep="sheet:s-pin2" value="${esc(drafts.get("sheet:s-pin2") ?? "")}" /></div>
      ${bio ? `<label class="row" style="margin-bottom:16px;cursor:pointer">
        <input type="checkbox" id="s-bio" ${sheetBio ? "checked" : ""} style="width:22px;height:22px" />
        <span>Izinkan sidik jari/wajah untuk membuka</span></label>` : ""}
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="simpan-pin" ${isBusy("global") ? "disabled" : ""}>
        ${busyText() ? esc(busyText()) : "Aktifkan kunci"}</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "matikanKunci") {
    const bio = lock?.biometricEnabled && lock?.biometricStatus === "available";
    body = `<h2>Matikan kunci aplikasi</h2>
      <p class="sub">Verifikasi dulu dengan PIN${bio ? " atau sidik jari/wajah" : ""}.
        Data tetap tersimpan terenkripsi di perangkat ini.</p>
      <div class="field" style="margin-top:16px"><label for="s-pin">PIN aplikasi</label>
        <input id="s-pin" type="password" inputmode="numeric" autocomplete="off" maxlength="12"
          data-keep="sheet:s-pin" value="${esc(drafts.get("sheet:s-pin") ?? "")}" /></div>
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="matikan-pin" ${isBusy("global") ? "disabled" : ""}>
        ${busyText() ? esc(busyText()) : "Matikan kunci"}</button>
      ${bio ? `<button class="btn soft block" style="margin-top:10px" data-act="matikan-bio"
        ${isBusy("global") ? "disabled" : ""}>Pakai sidik jari atau wajah</button>` : ""}
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "backup") {
    body = `<h2>Backup terenkripsi</h2>
      <p class="sub" style="line-height:1.55">Backup berisi data akun, grup, dan riwayat —
        <b>tidak</b> berisi sesi login. Setelah dipulihkan kamu tetap perlu login ulang
        tiap akun.</p>
      <div class="field" style="margin-top:16px"><label for="s-pass">Kata sandi backup (min. 8 karakter)</label>
        <input id="s-pass" type="password" autocomplete="new-password"
          data-keep="sheet:s-pass" value="${esc(drafts.get("sheet:s-pass") ?? "")}" /></div>
      <div class="field"><label for="s-pass2">Ulangi kata sandi</label>
        <input id="s-pass2" type="password" autocomplete="new-password"
          data-keep="sheet:s-pass2" value="${esc(drafts.get("sheet:s-pass2") ?? "")}" /></div>
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="simpan-backup" ${isBusy("global") ? "disabled" : ""}>
        ${busyText() ? esc(busyText()) : "Buat backup"}</button>
      <button class="btn soft block" style="margin-top:10px" data-act="buka-pulihkan"
        ${isBusy("global") ? "disabled" : ""}>Pulihkan dari backup</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "pulihkan") {
    const pv = restorePreview;
    body = `<h2>Pulihkan backup</h2>
      <p class="sub" style="line-height:1.55">Pilih berkas backup Muse Hub, lalu masukkan
        kata sandinya. Isi backup tidak berisi sesi login.</p>
      <button class="btn soft block" style="margin-top:16px" data-act="pilih-backup">
        ${restoreFileName ? esc(restoreFileName) : "Pilih berkas backup"}</button>
      <input type="file" id="file-backup" accept=".json,application/json" hidden aria-hidden="true" />
      <div class="field" style="margin-top:16px"><label for="s-pass">Kata sandi backup</label>
        <input id="s-pass" type="password" autocomplete="current-password"
          data-keep="sheet:s-pass" value="${esc(drafts.get("sheet:s-pass") ?? "")}" /></div>
      ${pv ? `<div class="card" style="margin-bottom:16px"><b>Isi backup</b>
        <p class="sub" style="margin-top:6px">${pv.accounts} akun \u00b7 ${pv.groups} grup \u00b7
        ${pv.directChats} chat pribadi${pv.exportedAtMs
          ? ` \u00b7 dibuat ${esc(fmtDate(pv.exportedAtMs))}` : ""}</p>
        <p class="sub small" style="margin-top:6px">Gabung: data backup ditambahkan,
        yang sama tidak diduplikat. Timpa: data lokal diganti isi backup.</p></div>` : ""}
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      ${pv
        ? `<button class="btn block" data-act="pulihkan-gabung" ${isBusy("global") ? "disabled" : ""}>
             ${busyText() ? esc(busyText()) : "Gabung dengan data lokal"}</button>
           <button class="btn danger block" style="margin-top:10px" data-act="pulihkan-timpa"
             ${isBusy("global") ? "disabled" : ""}>Timpa data lokal</button>`
        : `<button class="btn block" data-act="pratinjau-backup" ${isBusy("global") ? "disabled" : ""}>
             ${busyText() ? esc(busyText()) : "Periksa backup"}</button>`}
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  }
  return `<div class="overlay" data-act="overlay"><div class="sheet" role="dialog" aria-modal="true">
    <div class="grab" aria-hidden="true"></div>${body}</div></div>`;
}

/* ---------- render (jaga isi input + fokus + scroll chat) ---------- */
let lastScreenKey = "";
function render(): void {
  const screenKey = JSON.stringify(screen);
  const sameScreen = screenKey === lastScreenKey;
  document.body.classList.toggle("same-screen", sameScreen);
  lastScreenKey = screenKey;
  const keep = new Map<string, string>();
  app.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>("[data-keep]")
    .forEach((el) => keep.set(el.dataset.keep!, el.value));
  keep.forEach((v, k) => drafts.set(k, v));
  if (screen.name === "akun") akunCari = drafts.get("akun-cari") ?? akunCari;
  const active = document.activeElement as HTMLElement | null;
  const focusKey = active?.dataset?.keep;
  const selStart = (active as HTMLInputElement | null)?.selectionStart ?? null;
  const chatScroll = app.querySelector<HTMLElement>("#chat-scroll");
  const prevScrollTop = chatScroll?.scrollTop ?? 0;
  const prevWinScroll = window.scrollY;
  const wasBottom = !chatScroll ||
    chatScroll.scrollHeight - chatScroll.scrollTop - chatScroll.clientHeight < 90;

  let html: string;
  switch (screen.name) {
    case "boot": html = bootHtml(); break;
    case "mulai": html = mulaiHtml(); break;
    case "terkunci": html = terkunciHtml(); break;
    case "beranda": html = berandaHtml(); break;
    case "akun": html = akunHtml(); break;
    case "grup": html = grupHtml(); break;
    case "tugas": html = tugasHtml(); break;
    case "pengaturan": html = pengaturanHtml(); break;
    case "tambahAkun": html = profilFormHtml("tambah"); break;
    case "editProfil": html = profilFormHtml("edit", accountBy(screen.uuid)); break;
    case "detailAkun": html = detailAkunHtml(screen.uuid); break;
    case "chatPribadi": html = chatPribadiHtml(screen.uuid); break;
    case "buatGrup": html = buatGrupHtml(); break;
    case "chatGrup": html = chatGrupHtml(screen.id); break;
    case "broadcast": html = broadcastHtml(); break;
    case "skill": html = skillHtml(); break;
    case "keamanan": html = keamananHtml(); break;
    case "tentang": html = tentangHtml(); break;
  }
  app.innerHTML = desktopShellHtml(html) + sheetHtml() +
    (toastText ? `<div class="toast" role="status">${esc(toastText)}</div>` : "");

  if (focusKey) {
    const el = app.querySelector<HTMLInputElement | HTMLTextAreaElement>(
      `[data-keep="${CSS.escape(focusKey)}"]`);
    if (el) {
      el.focus();
      if (selStart != null) { try { el.setSelectionRange(selStart, selStart); } catch { /* abaikan */ } }
    }
  }
  const cs = app.querySelector<HTMLElement>("#chat-scroll");
  // Di bawah: ikuti pesan baru. Sedang membaca ke atas: posisi lama
  // dipulihkan agar tidak lompat saat snapshot masuk.
  if (cs) cs.scrollTop = wasBottom ? cs.scrollHeight : prevScrollTop;
  // Layar non-chat yang sama dirender ulang (snapshot/toast): posisi
  // scroll jendela dipertahankan, tidak lompat ke atas.
  else if (sameScreen && prevWinScroll > 0) window.scrollTo(0, prevWinScroll);
}

/* ---------- snapshot masuk ---------- */
let renderQueued = false;
function scheduleRender(): void {
  if (renderQueued) return;
  renderQueued = true;
  requestAnimationFrame(() => { renderQueued = false; render(); });
}
// Bukti kirim timeout sudah diterima backend (isUnknownProven):
// grup = pesan ber-id clientMsgId; pribadi hanya remoteId
// "client:<clientMsgId>:…" — kesamaan isi bukan bukti.
function unknownProven(item: QueuedSend): boolean {
  if (!snap) return false;
  const msgs = item.kind === "grup"
    ? groups().find((g) => g.id === item.id)?.messages ?? []
    : directMsgs(item.id);
  return isUnknownProven(item.kind, item.subId, msgs);
}
function applySnapshot(next: Snapshot): boolean {
  if (!isNewerSnapshot(lastStateVersion, next.stateVersion)) return false;
  if (next.stateVersion != null) lastStateVersion = next.stateVersion;
  // Pesan hasil patch tidak boleh mundur oleh snapshot yang dibuat
  // sebelum patch itu.
  if (snap && patchedMsgIds.size) {
    next = { ...next, groupChats: next.groupChats.map((g) => {
      const ids = patchedMsgIds.get(g.id);
      const local = snap!.groupChats.find((x) => x.id === g.id);
      if (!ids || !local) return g;
      const merged = mergePatchedMessages(local.messages, g.messages, ids);
      // Snapshot sudah menyusul patch: berhenti melindungi id itu.
      for (const id of [...ids]) {
        const mine = local.messages.find((m) => m.id === id);
        const theirs = g.messages.find((m) => m.id === id);
        if (!mine || (theirs && theirs.status === mine.status &&
            (theirs.content ?? "").length >= (mine.content ?? "").length))
          ids.delete(id);
      }
      if (!ids.size) patchedMsgIds.delete(g.id);
      return { ...g, messages: merged };
    }) };
  }
  snap = next;
  for (const a of next.accounts ?? []) {
    const before = prevAuth.get(a.uuid);
    if (before && before !== "authenticated" && a.authState === "authenticated" &&
        (pendingLoginUuid === a.uuid || before !== "unknown")) {
      toast(`Login berhasil — ${a.alias} terhubung.`);
      if (pendingLoginUuid === a.uuid) pendingLoginUuid = "";
    }
    prevAuth.set(a.uuid, a.authState);
  }
  render();
  // Kirim timeout yang terbukti diterima: bersihkan composer +
  // idempotensi, lalu lanjutkan antrean chat itu.
  for (const [chatKey, item] of [...unknownSend]) {
    if (unknownProven(item)) {
      unknownSend.delete(chatKey);
      // Paling banyak satu item antre berpayload sama adalah kirim
      // ulang yang sama; sisanya bisa memang sengaja diantrekan.
      sendQueue.set(chatKey,
        dropFirstFingerprint(sendQueue.get(chatKey) ?? [], item.fingerprint));
      persistQueue();
      clearSentComposer(chatKey, item);
      if (pendingSubmission.get(chatKey)?.id === item.subId)
        pendingSubmission.delete(chatKey);
      void drainQueue(chatKey);
    }
  }
  return true;
}
async function refresh(): Promise<void> {
  applySnapshot(await withTimeout(invoke<Snapshot>("get_manager_state"), 20_000));
}
// Patch/stream target tak dikenal: satu refresh terkoalesce (sedang
// berjalan atau baru <3 dtk lalu = lewati) agar tidak loop refresh.
let refreshCoalesceUntil = 0;
function scheduleRefresh(): void {
  const now = Date.now();
  if (now < refreshCoalesceUntil) return;
  refreshCoalesceUntil = now + 3_000;
  void refresh().catch(() => undefined)
    .finally(() => { refreshCoalesceUntil = Date.now() + 3_000; });
}

/* ---------- berkas: gambar profil + lampiran ---------- */
function resizeImage(file: File, maxDim = 512): Promise<string> {
  return new Promise((res, rej) => {
    if (imageTooLarge(file.size)) { rej(new Error("gambar-terlalu-besar")); return; }
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      URL.revokeObjectURL(url);
      if (imageTooLarge(file.size, img.naturalWidth, img.naturalHeight)) {
        rej(new Error("gambar-terlalu-besar")); return;
      }
      const scale = Math.min(1, maxDim / Math.max(img.width, img.height));
      const c = document.createElement("canvas");
      c.width = Math.max(1, Math.round(img.width * scale));
      c.height = Math.max(1, Math.round(img.height * scale));
      c.getContext("2d")!.drawImage(img, 0, 0, c.width, c.height);
      res(c.toDataURL("image/jpeg", 0.82));
    };
    img.onerror = () => { URL.revokeObjectURL(url); rej(new Error("gambar")); };
    img.src = url;
  });
}
async function fileToAttachment(file: File): Promise<Attachment> {
  const dataBase64 = await new Promise<string>((res, rej) => {
    const r = new FileReader();
    r.onload = () => res(String(r.result).split(",")[1] ?? "");
    r.onerror = () => rej(new Error("berkas"));
    r.readAsDataURL(file);
  });
  // Thumbnail kecil via canvas; gagal resize = ikon saja, bukan
  // gambar penuh di DOM.
  const thumb = /^image\/(png|jpe?g|gif|webp|bmp)$/.test(file.type)
    ? await resizeImage(file, 96).catch(() => undefined) : undefined;
  return {
    name: file.name, mimeType: file.type || "application/octet-stream",
    dataBase64, size: file.size, thumb,
  };
}
let pendingImageKind: "avatar" | "latar" = "avatar";
let pendingAttachKey = "";
const attachingChats = new Set<string>(); // kunci baca lampiran per chat
document.addEventListener("change", (e) => {
  const input = e.target as HTMLInputElement;
  if (input.id === "s-bio") { sheetBio = input.checked; return; }
  const files = [...(input.files ?? [])];
  const file = files[0];
  if (!file) return;
  if (input.id === "file-gambar") {
    void resizeImage(file).then((dataUrl) => {
      if (pendingImageKind === "avatar") formAvatar = dataUrl; else formBg = dataUrl;
      render();
    }).catch((e: Error) => toast(e.message === "gambar-terlalu-besar"
      ? "Gambar terlalu besar (maks 20 MB / 12000 piksel). Pilih gambar lebih kecil."
      : "Gambar tidak bisa dibaca. Coba gambar lain."));
  } else if (input.id === "file-backup") {
    if (file.size > 25 * 1024 * 1024) { toast("Berkas backup lebih dari 25 MB."); return; }
    void file.text().then((text) => {
      restoreContent = text; restoreFileName = file.name; restorePreview = null;
      sheetError = ""; render();
    }).catch(() => toast("Berkas backup tidak bisa dibaca."));
  } else if (input.id === "file-lampiran") {
    const chatKey = pendingAttachKey;
    // Kunci per chat: pilihan kedua selagi yang pertama dibaca tidak
    // boleh menimpa/menggandakan daftar lampiran.
    if (attachingChats.has(chatKey)) {
      toast("Lampiran sebelumnya masih diproses. Tunggu sebentar."); return;
    }
    const err = attachmentError(
      (attachMap.get(chatKey) ?? []).map((f) => f.size),
      files.map((f) => f.size));
    if (err) { toast(err); return; } // sheet tetap terbuka, tidak ada yang ditambah
    attachingChats.add(chatKey);
    void Promise.all(files.map(fileToAttachment)).then((atts) => {
      // Baca ulang daftar terkini saat selesai + validasi lagi:
      // daftar bisa berubah selagi berkas dibaca.
      const current = attachMap.get(chatKey) ?? [];
      const lateErr = attachmentError(current.map((f) => f.size),
        atts.map((f) => f.size));
      if (lateErr) { toast(lateErr); return; }
      attachMap.set(chatKey, [...current, ...atts]);
      closeSheet(); render();
    }).catch(() => toast("Berkas tidak bisa dibaca. Coba berkas lain."))
      .finally(() => attachingChats.delete(chatKey));
  }
});

/* ---------- aksi ---------- */
function go(s: Screen): void { screen = s; mentionOpenFor = ""; render(); window.scrollTo(0, 0); }
function navTo(arg: string): void {
  if (arg.startsWith("detail:")) return go({ name: "detailAkun", uuid: arg.slice(7) });
  if (arg === "tambahAkun") {
    formAvatar = ""; formBg = ""; formColor = AVATAR_COLORS[0];
    formAnimal = ""; formBgColor = "";
    drafts.delete("profil-nama"); drafts.delete("profil-role");
  }
  if (arg === "buatGrup") { grupSelected = new Set(); grupMode = "parallel"; drafts.delete("grup-nama"); }
  go({ name: arg } as Screen);
}
const inputVal = (id: string): string =>
  document.querySelector<HTMLInputElement>(`#${id}`)?.value ?? "";
const chatKeyOf = (kind: "direct" | "grup", id: string): string =>
  kind === "direct" ? `pribadi:${id}` : `grup:${id}`;

// Bersihkan composer hanya bila draft belum berubah sejak item dibuat
// (generasi sama + isi sama): teks yang diketik ulang persis sama
// sesudahnya adalah draft baru dan tidak boleh ikut terhapus.
function clearSentComposer(chatKey: string, item: QueuedSend): void {
  if (item.preset) return; // pilihan kartu: draft/lampiran bukan miliknya
  if ((draftGen.get(chatKey) ?? 0) === item.gen &&
      (drafts.get(`chat:${chatKey}`) ?? "") === item.raw) {
    drafts.set(`chat:${chatKey}`, "");
    const ta = app.querySelector<HTMLTextAreaElement>(
      `[data-keep="chat:${CSS.escape(chatKey)}"]`);
    if (ta && ta.value === item.raw) ta.value = "";
    persistDrafts();
  }
  const sent = new Set(item.atts);
  const rest = (attachMap.get(chatKey) ?? []).filter((f) => !sent.has(f));
  if (rest.length) attachMap.set(chatKey, rest); else attachMap.delete(chatKey);
}
// Kirim gagal pasti: kembalikan isi ke composer agar tidak hilang,
// digabung dengan draft baru bila ada.
function restoreQueued(chatKey: string, item: QueuedSend): void {
  if (item.preset) return; // label pilihan tetap di kartu, draft utuh
  const cur = drafts.get(`chat:${chatKey}`) ?? "";
  drafts.set(`chat:${chatKey}`,
    cur.trim() && cur !== item.raw ? `${item.raw}\n${cur}` : item.raw);
  draftGen.set(chatKey, (draftGen.get(chatKey) ?? 0) + 1);
  attachMap.set(chatKey,
    [...item.atts, ...(attachMap.get(chatKey) ?? [])]);
  persistDrafts();
}

// Hasil: true = boleh lanjut antrean; false = berhenti (hasil belum
// diketahui sesudah timeout, antrean ditahan sampai ada bukti).
async function dispatchSend(item: QueuedSend): Promise<boolean> {
  const chatKey = chatKeyOf(item.kind, item.id);
  const content = item.text || item.atts.map((f) => f.name).join(", ");
  const invokeSend = (): Promise<Snapshot> => {
    if (item.kind === "direct") {
      // clientMsgId: backend direct mengikat ID ini ke fingerprint
      // payload (send_direct_message_with_client_id).
      return invoke<Snapshot>("send_direct_message", {
        providerId: "muse", uuid: item.id, content, clientMsgId: item.subId,
        attachments: item.atts.map(({ thumb: _t, ...rest }) => rest),
      });
    }
    const g = groups().find((x) => x.id === item.id);
    const eligible = g ? eligibleMembers(g).map((a) => a.uuid) : [];
    const { targetMembers, autoChannels } =
      groupTargetPayload(item.target, eligible);
    return invoke<Snapshot>("send_group_message", {
      groupId: item.id, content, targetMembers, autoChannels,
      attachments: item.atts.map(({ thumb: _t, ...rest }) => rest),
      replyToId: null, templateId: null, clientMsgId: item.subId,
    });
  };
  let timedOut = false;
  const rawPromise = (async () => {
    const token = ++busySeq;
    busyMap.set(chatKey, { label: "Mengirim…", token }); render();
    try { return await invokeSend(); }
    finally {
      if (busyMap.get(chatKey)?.token === token) busyMap.delete(chatKey);
      render();
    }
  })();
  // Invoke yang selesai sesudah timeout tetap membuktikan hasil.
  void rawPromise.then((result) => {
    if (!timedOut) return;
    unknownSend.delete(chatKey);
    clearSentComposer(chatKey, item);
    if (pendingSubmission.get(chatKey)?.id === item.subId)
      pendingSubmission.delete(chatKey);
    applySnapshot(result);
    void drainQueue(chatKey);
  }, () => {
    if (!timedOut) return;
    unknownSend.delete(chatKey);
    item.failed = true;
    if (item.optionKey) clickedOptions.delete(item.optionKey);
    restoreQueued(chatKey, item);
    toast("Pesan sebelumnya ternyata gagal terkirim dan dikembalikan ke kolom tulis.");
    render();
    void drainQueue(chatKey);
  });
  try {
    const result = await withTimeout(rawPromise, 60_000);
    clearSentComposer(chatKey, item);
    mentionOpenFor = "";
    if (pendingSubmission.get(chatKey)?.id === item.subId)
      pendingSubmission.delete(chatKey);
    applySnapshot(result);
    return true;
  } catch (e) {
    if (isTimeout(e)) {
      // Timeout bukan gagal: pesan mungkin sudah diterima. Tahan
      // antrean, pertahankan draft+ID, sinkronkan untuk bukti.
      timedOut = true;
      unknownSend.set(chatKey, item);
      toast("Status kirim belum diketahui. Menyinkronkan…");
      void refresh().catch(() =>
        toast("Status kirim belum diketahui. Periksa chat sebelum mengirim ulang."));
      render();
      return false;
    }
    toast(errText(e));
    item.failed = true;
    // Gagal pasti: kartu pilihan boleh diklik lagi.
    if (item.optionKey) clickedOptions.delete(item.optionKey);
    if (item.queued) restoreQueued(chatKey, item);
    render();
    return true;
  }
}

// preset = label kartu muse_options: jalur kirim yang sama (target/
// mode chip tetap), tanpa membaca/menimpa draft & lampiran composer.
// Hasil true = diterima (terkirim/antre/hasil belum diketahui).
async function sendChat(kind: "direct" | "grup", id: string,
                        preset?: { text: string; optionKey: string },
): Promise<boolean> {
  const chatKey = chatKeyOf(kind, id);
  const raw = preset ? preset.text : drafts.get(`chat:${chatKey}`) ?? "";
  const text = raw.trim();
  const atts = preset ? [] : [...(attachMap.get(chatKey) ?? [])];
  if (!text && atts.length === 0) return false;
  const attErr = attachmentError([], atts.map((f) => f.size));
  if (attErr) { toast(attErr); return false; }
  const target = kind === "grup" ? (mentionTarget.get(id) ?? ALL_TARGET) : "";
  let mode = "";
  if (kind === "grup") {
    const g = groups().find((x) => x.id === id);
    if (!g) return false;
    mode = g.workflowMode;
    // Chip "Ke" sumber kebenaran: mention dikenal di teks ditolak
    // terang-terangan, bukan diam-diam mengalahkan chip.
    const mention = findKnownMention(text, memberNames(g));
    if (mention) {
      toast(preset
        ? `Pilihan ini mengandung sebutan ${mention} yang akan mengubah tujuan. Ketik jawabanmu sendiri lewat kolom tulis.`
        : `Sebutan ${mention} di teks tidak dipakai untuk routing. Hapus sebutan itu dan atur tujuan lewat chip Ke.`);
      return false;
    }
    const eligible = eligibleMembers(g);
    if (eligible.length === 0) {
      toast("Tidak ada anggota terhubung di grup ini. Login ulang anggota dulu.");
      return false;
    }
    if (target !== ALL_TARGET && target !== AUTO_TARGET &&
        !eligible.some((a) => a.uuid === target)) {
      toast("Anggota tujuan belum login atau tidak tersedia. Pilih tujuan lain atau login ulang.");
      return false;
    }
    if (mode === "review" &&
        (target === AUTO_TARGET ||
          (target !== ALL_TARGET) ||
          eligible.length < 2)) {
      toast("Mode Review butuh minimal 2 peserta. Pilih Semua atau ganti mode.");
      return false;
    }
    if (mode === "commander" &&
        (eligible.length < 2 ||
          (g.commander && target === g.commander.uuid))) {
      toast("Mode Komandan butuh pekerja selain komandan. Pilih Semua atau anggota pekerja.");
      return false;
    }
  }
  const content = text || atts.map((f) => f.name).join(", ");
  const fingerprint = submissionFingerprint({
    kind, id, content, target, mode, attachments: atts });
  // ID unik per item; hanya dipakai ulang bila payload persis sama
  // dengan kirim sebelumnya yang hasilnya belum terbukti sukses.
  let sub = pendingSubmission.get(chatKey);
  if (!sub || sub.fingerprint !== fingerprint) {
    sub = { fingerprint, id: crypto.randomUUID() };
    pendingSubmission.set(chatKey, sub);
  }
  const item: QueuedSend = {
    kind, id, raw, text, atts, target, subId: sub.id, fingerprint,
    gen: draftGen.get(chatKey) ?? 0, mode, queued: false,
    preset: !!preset, optionKey: preset?.optionKey,
  };
  if (isBusy(chatKey) || unknownSend.has(chatKey) ||
      (sendQueue.get(chatKey)?.length ?? 0) > 0) {
    const queue = sendQueue.get(chatKey) ?? [];
    if (queue.length >= 10) {
      toast("Antrean chat ini penuh (10 pesan). Tunggu sampai terkirim dulu.");
      return false;
    }
    item.queued = true;
    sendQueue.set(chatKey, [...queue, item]);
    const saved = persistQueue();
    clearSentComposer(chatKey, item);
    toast(saved
      ? "Pesan diantrekan — terkirim berurutan setelah pesan sebelumnya."
      : "Pesan diantrekan di sesi ini, tetapi penyimpanan HP penuh — antrean hilang bila aplikasi ditutup.");
    render();
    void drainQueue(chatKey);
    return true;
  }
  if (await dispatchSend(item)) await drainQueue(chatKey);
  return !item.failed;
}
// Drain antrean chat ini sampai kosong, termasuk item yang masuk
// selagi item sebelumnya dikirim (pesan ketiga+ tidak macet).
// Dipanggil juga setelah retry/berhenti/ganti mode selesai.
const draining = new Set<string>();
function restoredStaleReason(item: QueuedSend): string | null {
  // Fingerprint tersimpan harus cocok payloadnya; tidak cocok =
  // data antrean rusak/berubah, jangan dipercaya.
  if (item.fingerprint && item.fingerprint !== submissionFingerprint({
    kind: item.kind, id: item.id, content: item.text,
    target: item.target, mode: item.mode, attachments: [],
  })) return "data antrean berubah";
  if (item.kind === "direct") {
    const a = accountBy(item.id);
    return queuedSendStaleReason(item, {
      exists: !!a, canSend: a?.authState === "authenticated" });
  }
  const g = groups().find((x) => x.id === item.id);
  const eligible = g ? eligibleMembers(g) : [];
  return queuedSendStaleReason(item, {
    exists: !!g, canSend: eligible.length > 0, mode: g?.workflowMode,
    targetOk: item.target === ALL_TARGET || item.target === AUTO_TARGET ||
      eligible.some((a) => a.uuid === item.target),
  });
}
async function drainQueue(chatKey: string): Promise<void> {
  if (draining.has(chatKey) || isBusy(chatKey) || unknownSend.has(chatKey))
    return;
  draining.add(chatKey);
  try {
    await drainQueueLoop(() => {
      if (isBusy(chatKey) || unknownSend.has(chatKey)) return undefined;
      const queue = sendQueue.get(chatKey) ?? [];
      const next = queue[0];
      if (!next) return undefined;
      sendQueue.set(chatKey, queue.slice(1));
      persistQueue();
      return next;
    }, async (item) => {
      // Antrean persisten: mode/target/akun bisa berubah selagi
      // aplikasi tertutup. Berubah = kembalikan jadi draft + beri
      // tahu, jangan kirim diam-diam dengan routing baru.
      if (item.restored) {
        const stale = restoredStaleReason(item);
        if (stale) {
          restoreQueued(chatKey, item);
          toast(`Pesan antre tidak dikirim otomatis (${stale}) — dikembalikan ke kolom tulis.`);
          persistQueue(); render();
          return true;
        }
        item.restored = false;
      }
      const ok = await dispatchSend(item);
      persistQueue();
      return ok;
    });
  } finally {
    draining.delete(chatKey);
    render();
  }
}

// Sinkron kuota: manual ber-toast; otomatis sesudah unlock senyap
// (tanpa toast mengganggu), guard busy yang sama.
async function syncQuota(silent: boolean): Promise<void> {
  if (isBusy("kuota")) return;
  const authCount = accounts()
    .filter((a) => a.authState === "authenticated").length;
  try {
    const r = await withBusy("Menyinkronkan kuota\u2026", () =>
      invoke<{ snapshot: Snapshot; attempted: number; succeeded: number }>(
        "trigger_quota_sync"),
      { key: "kuota", timeoutMs: quotaSyncTimeoutMs(authCount) });
    applySnapshot(r.snapshot);
    if (!silent) toast(quotaSyncMessage(r.attempted, r.succeeded));
  } catch (e) {
    if (silent) return;
    // Timeout frontend bukan kegagalan backend: sinkron mungkin
    // masih berjalan dan snapshotnya tiba lewat event.
    if (isTimeout(e))
      toast("Sinkron kuota masih berjalan di latar. Data diperbarui saat selesai.");
    else toast(errText(e));
  }
}

document.addEventListener("click", (e) => {
  const el = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
  if (!el) return;
  const act = el.dataset.act!; const arg = el.dataset.arg ?? "";
  if (act === "overlay") { if (e.target === el) { closeSheet(); render(); } return; }
  void handle(act, arg, el);
});
document.addEventListener("keydown", (e) => {
  const el = e.target as HTMLElement;
  if ((e.key === "Enter" || e.key === " ") && el.getAttribute("role") === "switch") {
    e.preventDefault(); void handle(el.dataset.act!, "", el);
  }
  if (e.key === "Enter" && !e.shiftKey && el.tagName === "TEXTAREA" && el.dataset.keep?.startsWith("chat:")) {
    e.preventDefault();
    const key = el.dataset.keep.slice(5);
    if (key.startsWith("pribadi:")) void sendChat("direct", key.slice(8));
    else if (key.startsWith("grup:")) void sendChat("grup", key.slice(5));
  }
});
document.addEventListener("input", (e) => {
  const el = e.target as HTMLInputElement | HTMLTextAreaElement;
  const keep = el.dataset?.keep;
  if (!keep) return;
  drafts.set(keep, el.value);
  if (keep === "akun-cari") { akunCari = el.value; render(); }
  if (keep === "skill-cari") { skillCari = el.value; render(); }
  if (keep.startsWith("chat:")) {
    const chatKey = keep.slice(5);
    draftGen.set(chatKey, (draftGen.get(chatKey) ?? 0) + 1);
    persistDrafts();
  }
  if (keep.startsWith("chat:grup:") && /@[^\s@]*$/.test(el.value)) {
    if (mentionOpenFor !== keep.slice(5)) {
      mentionOpenFor = keep.slice(5); render();
    }
  } else if (mentionOpenFor && keep === `chat:${mentionOpenFor}` &&
      !/@[^\s@]*$/.test(el.value)) {
    mentionOpenFor = ""; render();
  }
});

async function handle(act: string, arg: string, el: HTMLElement): Promise<void> {
  switch (act) {
    case "noop": return;
    case "nav": navTo(arg); return;
    case "boot-retry": void boot(); return;
    case "mulai":
      localStorage.setItem("mh-pernah-mulai", "1"); go({ name: "beranda" }); return;
    case "detail-akun": go({ name: "detailAkun", uuid: arg }); return;
    case "chat-akun": go({ name: "chatPribadi", uuid: arg }); return;
    case "chat-grup": go({ name: "chatGrup", id: arg }); return;
    case "akun-filter": akunFilter = arg as typeof akunFilter; render(); return;
    case "pilih-hewan": formAnimal = formAnimal === arg ? "" : arg; render(); return;
    case "pilih-latar-warna": formBgColor = formBgColor === arg ? "" : arg; render(); return;
    case "broadcast-akun":
      if (broadcastSelected.has(arg)) broadcastSelected.delete(arg);
      else broadcastSelected.add(arg);
      render(); return;
    case "kirim-broadcast": {
      const prompt = (drafts.get("broadcast-prompt") ?? "").trim();
      const uuids = [...broadcastSelected]
        .filter((u) => accountBy(u)?.authState === "authenticated");
      if (!uuids.length) { toast("Pilih minimal satu akun terhubung."); return; }
      if (!prompt) { toast("Prompt broadcast wajib diisi."); return; }
      broadcastRun = { at: Date.now(), uuids, prompt };
      render();
      const results = await withBusy("Mengirim broadcast…", () =>
        Promise.all(uuids.map((u) => sendChat("direct", u,
          { text: prompt, optionKey: `broadcast:${u}:${broadcastRun!.at}` }))),
        { key: "broadcast", timeoutMs: 120_000 }).catch(() => uuids.map(() => false));
      const ok = results.filter(Boolean).length;
      toast(ok === uuids.length
        ? `Broadcast terkirim ke ${ok} akun. Jawaban tampil berdampingan.`
        : `Broadcast diterima ${ok}/${uuids.length} akun. Sisanya periksa chat akunnya.`);
      render(); return;
    }
    case "skill-akun": skillAccount = arg; render(); return;
    case "pasang-skill": {
      const parsed = parseGithubRepo(drafts.get("skill-repo") ?? "");
      const skill = (drafts.get("skill-nama") ?? "").trim();
      const target = accounts().find((a) => a.uuid === skillAccount &&
        a.authState === "authenticated")
        ?? accounts().find((a) => a.authState === "authenticated");
      if (!parsed) { toast("Link repo harus https://github.com/pemilik/repo"); return; }
      if (!skill) { toast("Nama skill wajib diisi."); return; }
      if (!target) { toast("Belum ada akun terhubung untuk tujuan skill."); return; }
      const msg = skillInstallMessage(parsed.url);
      go({ name: "chatPribadi", uuid: target.uuid });
      const accepted = await sendChat("direct", target.uuid,
        { text: msg, optionKey: `skill:${target.uuid}:${Date.now()}` });
      if (accepted) {
        saveSkillRecords([{ uuid: target.uuid, repo: parsed.repo,
          repoUrl: parsed.url, skill, status: "Permintaan terkirim",
          at: Date.now() }, ...skillRecords()]);
        toast(`Permintaan pasang skill terkirim ke ${target.alias}.`);
      } else toast("Permintaan skill gagal terkirim. Periksa chat akun tujuan.");
      render(); return;
    }
    case "hapus-skill": {
      const records = skillRecords();
      const rec = records[Number(arg)];
      if (!rec) return;
      const a = accountBy(rec.uuid);
      if (!a || a.authState !== "authenticated") {
        toast("Akun tujuan skill belum login. Login dulu untuk mengirim permintaan hapus.");
        return;
      }
      go({ name: "chatPribadi", uuid: rec.uuid });
      const accepted = await sendChat("direct", rec.uuid,
        { text: skillRemoveMessage(rec.repo, rec.skill),
          optionKey: `skill-hapus:${rec.uuid}:${Date.now()}` });
      if (accepted) {
        rec.status = "Diminta hapus"; saveSkillRecords(records);
        toast("Permintaan hapus skill terkirim.");
      } else toast("Permintaan hapus gagal terkirim.");
      render(); return;
    }
    case "toggle-remote": case "toggle-ekstensi":
    case "toggle-computer": case "toggle-backup-auto": {
      const key = act === "toggle-remote" ? "remote"
        : act === "toggle-ekstensi" ? "ekstensi"
        : act === "toggle-computer" ? "computerUse" : "backupAuto";
      const prefs = secPrefs();
      const label = key === "remote" ? "Remote" : key === "ekstensi"
        ? "Ekstensi browser" : key === "computerUse" ? "Computer use"
        : "Backup otomatis";
      if (prefs[key]) { prefs[key] = false; saveSecPrefs(prefs);
        toast(`${label} mati.`); render(); return; }
      // Menyalakan fondasi wajib persetujuan eksplisit; fiturnya
      // sendiri belum tersedia dan dinyatakan begitu.
      sheet = { kind: "konfirmasi", judul: `Aktifkan fondasi ${label}?`,
        isi: key === "computerUse"
          ? "Computer use buatan sendiri. Fondasi ini belum bisa mengendalikan komputer; nanti setiap aksi wajib persetujuanmu satu per satu."
          : `Fondasi ${label} belum tersedia sebagai fitur berjalan. Saklar ini hanya menyimpan pilihanmu di perangkat ini.`,
        tombol: "Setujui dan aktifkan",
        aksi: () => { const v = secPrefs(); v[key] = true; saveSecPrefs(v);
          closeSheet(); toast(`Fondasi ${label} aktif — fiturnya belum tersedia.`); render(); } };
      render(); return;
    }
    case "jadwal-backup": {
      const prefs = secPrefs(); prefs.backupJadwal = arg; saveSecPrefs(prefs);
      toast(`Jadwal backup otomatis: ${arg} (belum berjalan otomatis).`);
      render(); return;
    }
    case "buka-tambah-anggota":
      sheet = { kind: "tambahAnggota", groupId: arg }; render(); return;
    case "tambah-anggota": {
      const g = groups().find((x) => x.id === arg);
      const uuid = el.dataset.uuid ?? "";
      if (!g || !uuid) return;
      const members = [...g.members, { providerId: "muse", uuid }];
      const r = await run("Menambah anggota…", () =>
        invoke<Snapshot>("update_group_chat",
          { groupId: arg, name: g.name, members }),
        { key: `grup:${arg}`, timeoutMs: 60_000 });
      closeSheet();
      if (r) { applySnapshot(r); toast("Anggota ditambahkan."); }
      render(); return;
    }
    case "tugas-tab": tugasTab = arg as typeof tugasTab; render(); return;
    case "sync-kuota": await syncQuota(false); return;
    case "dismiss-notice": {
      dismissedNotice = snap?.notice ?? "";
      render();
      const r = await run("Menutup pemberitahuan…", () =>
        invoke<Snapshot>("dismiss_notice"));
      if (r) applySnapshot(r);
      return;
    }
    case "muse-option": {
      const chatKey = arg; const msgId = el.dataset.msg ?? "";
      const idx = Number(el.dataset.idx ?? -1);
      const optionKey = `${chatKey}:${msgId}`;
      if (!msgId || idx < 0 || clickedOptions.has(optionKey) ||
          isBusy(chatKey)) return;
      // Label dibaca ulang dari snapshot, bukan dari atribut tombol.
      const msgs = chatKey.startsWith("grup:")
        ? groups().find((g) => g.id === chatKey.slice(5))?.messages ?? []
        : directMsgs(chatKey.slice(8));
      const msg = msgs.find((m) => m.id === msgId);
      const label = msg
        ? parseMuseOptions(cleanContent(msg.content ?? "")).options[idx]
        : undefined;
      if (!msg || !label) return;
      if (msgs.slice(msgs.indexOf(msg) + 1).some((n) => n.role === "user"))
        return; // kartu lama
      clickedOptions.add(optionKey); render();
      const accepted = chatKey.startsWith("grup:")
        ? await sendChat("grup", chatKey.slice(5), { text: label, optionKey })
        : await sendChat("direct", chatKey.slice(8), { text: label, optionKey });
      if (!accepted) { clickedOptions.delete(optionKey); render(); }
      return;
    }
    /* --- PIN terkunci --- */
    case "pin-key":
      if (arg === "hapus") pinEntry = pinEntry.slice(0, -1);
      else if (pinEntry.length < 12) pinEntry += arg;
      lockMsg = ""; render(); return;
    case "pin-buka": {
      const pin = pinEntry;
      try {
        lock = await withBusy("Membuka\u2026", () =>
          invoke<LockState>("unlock_with_pin", { pin }),
          { key: "pin", timeoutMs: 20_000 });
        pinEntry = ""; lockMsg = ""; await afterUnlock();
      } catch (err) {
        pinEntry = "";
        const code = errorCode(err);
        if (code === "MH-LOCK-03") {
          lock = await withTimeout(invoke<LockState>("get_lock_state"), 12_000)
            .catch(() => lock);
          startCountdown(lock?.retryAfterSecs ?? 30);
        }
        lockMsg = errText(err);
        lockShake = true; window.setTimeout(() => { lockShake = false; }, 400);
        render();
      }
      return;
    }
    case "pin-bio": {
      try {
        lock = await withBusy("Memverifikasi\u2026", () =>
          invoke<LockState>("unlock_with_biometric"),
          { key: "pin", timeoutMs: 60_000 });
        pinEntry = ""; lockMsg = ""; await afterUnlock();
      } catch (err) { lockMsg = errText(err); render(); }
      return;
    }
    /* --- profil --- */
    case "pilih-warna": formColor = arg; render(); return;
    case "pilih-gambar": {
      pendingImageKind = arg as "avatar" | "latar";
      document.querySelector<HTMLInputElement>("#file-gambar")?.click(); return;
    }
    case "edit-akun": {
      const a = accountBy(arg);
      formAvatar = ""; formBg = ""; formAnimal = ""; formBgColor = "";
      formColor = a?.avatarColor && AVATAR_COLORS.includes(a.avatarColor)
        ? a.avatarColor : AVATAR_COLORS[0];
      drafts.set("profil-nama", a?.alias ?? ""); drafts.set("profil-role", a?.role ?? "");
      go({ name: "editProfil", uuid: arg }); return;
    }
    case "simpan-tambah": {
      const nama = (drafts.get("profil-nama") ?? "").trim();
      if (!nama) { toast("Nama akun wajib diisi."); return; }
      const before = new Set(accounts().map((a) => a.uuid));
      const created = await run("Menyiapkan akun…", () =>
        invoke<Snapshot>("add_account",
          { providerId: "muse", alias: nama, timezone: null, groupName: null }));
      if (!created) return;
      applySnapshot(created);
      const baru = created.accounts.find((a) => !before.has(a.uuid));
      if (!baru) { toast("Akun tersimpan, tetapi tidak ditemukan untuk login."); go({ name: "akun" }); return; }
      const updated = await run("Menyimpan profil…", () =>
        invoke<Snapshot>("update_account_profile", {
          providerId: "muse", uuid: baru.uuid, alias: nama,
          role: (drafts.get("profil-role") ?? "").trim() || null,
          avatarColor: formBgColor || formColor,
          profileAvatarUrl: formAvatar || null, backgroundUrl: formBg || null,
        }));
      if (updated) applySnapshot(updated);
      pendingLoginUuid = baru.uuid;
      const switched = await run("Membuka login Muse…", () =>
        invoke<Snapshot>("switch_account", { providerId: "muse", uuid: baru.uuid }),
        { key: `akun:${baru.uuid}`, timeoutMs: 60_000 });
      if (switched) { applySnapshot(switched); toast("Selesaikan login Muse di jendela yang terbuka."); }
      else toast("Akun tersimpan, tetapi login gagal dibuka. Coba Login ulang dari detail akun.");
      go({ name: "detailAkun", uuid: baru.uuid }); return;
    }
    case "simpan-edit": {
      const nama = (drafts.get("profil-nama") ?? "").trim();
      if (!nama) { toast("Nama akun wajib diisi."); return; }
      const a = accountBy(arg);
      const r = await run("Menyimpan…", () =>
        invoke<Snapshot>("update_account_profile", {
          providerId: "muse", uuid: arg, alias: nama,
          role: (drafts.get("profil-role") ?? "").trim() || null,
          avatarColor: formColor,
          profileAvatarUrl: formAvatar || a?.profileAvatarUrl || null,
          backgroundUrl: formBg || a?.backgroundUrl || null,
        }));
      if (r) { applySnapshot(r); toast("Profil tersimpan."); go({ name: "detailAkun", uuid: arg }); }
      return;
    }
    case "login-akun": {
      pendingLoginUuid = arg;
      const r = await run("Membuka Muse…", () =>
        invoke<Snapshot>("switch_account", { providerId: "muse", uuid: arg }),
        { key: `akun:${arg}`, timeoutMs: 60_000 });
      if (r) { applySnapshot(r); toast("Selesaikan login Muse di jendela yang terbuka."); }
      else toast("Login gagal dibuka. Periksa koneksi lalu coba lagi.");
      return;
    }
    case "logout-akun": {
      const a = accountBy(arg);
      sheet = { kind: "konfirmasi", judul: "Logout akun ini?",
        isi: `Sesi login ${a?.alias ?? "akun ini"} akan dihapus dari HP ini. Akun dan riwayatnya tetap ada, kamu bisa login lagi nanti.`,
        tombol: "Logout", busyKey: `akun:${arg}`,
        aksi: () => void (async () => {
          const r = await run("Logout…", () => invoke<Snapshot>("clear_account_data",
            { providerId: "muse", uuid: arg, force: true }),
            { key: `akun:${arg}`, timeoutMs: 60_000 });
          closeSheet();
          if (r) { applySnapshot(r); toast("Sudah logout."); }
          render();
        })() };
      render(); return;
    }
    case "hapus-akun": {
      const a = accountBy(arg);
      sheet = { kind: "konfirmasi", judul: "Hapus akun ini?",
        isi: `${a?.alias ?? "Akun ini"} beserta sesi dan riwayat chat pribadinya akan dihapus dari HP ini. Tindakan ini tidak bisa dibatalkan.`,
        tombol: "Hapus akun", busyKey: `akun:${arg}`,
        aksi: () => void (async () => {
          const r = await run("Menghapus…", () => invoke<Snapshot>("remove_account",
            { providerId: "muse", uuid: arg }),
            { key: `akun:${arg}`, timeoutMs: 60_000 });
          closeSheet();
          if (r) { applySnapshot(r); toast("Akun dihapus."); go({ name: "akun" }); }
          render();
        })() };
      render(); return;
    }
    /* --- chat --- */
    case "buka-lampirkan": sheet = { kind: "lampirkan", chatKey: arg }; sheetError = ""; render(); return;
    case "lampiran-pilih": {
      if (sheet?.kind !== "lampirkan") return;
      pendingAttachKey = sheet.chatKey;
      const input = document.querySelector<HTMLInputElement>("#file-lampiran");
      if (!input) return;
      input.accept = arg === "file" ? "*/*" : "image/*";
      input.multiple = arg !== "kamera";
      if (arg === "kamera") input.setAttribute("capture", "environment");
      else input.removeAttribute("capture");
      input.click(); return;
    }
    case "hapus-lampiran": {
      const list = attachMap.get(arg) ?? [];
      list.splice(Number(el.dataset.idx ?? 0), 1);
      attachMap.set(arg, list); render(); return;
    }
    case "kirim-direct": await sendChat("direct", arg); return;
    case "kirim-grup": await sendChat("grup", arg); return;
    case "retry-direct": {
      const r = await run("Mencoba lagi…", () => invoke<Snapshot>("retry_direct_message",
        { providerId: "muse", uuid: arg, msgId: el.dataset.msg }),
        { key: `pribadi:${arg}`, timeoutMs: 60_000 });
      if (r) applySnapshot(r);
      await drainQueue(`pribadi:${arg}`); return;
    }
    case "retry-grup": {
      const r = await run("Mencoba lagi…", () => invoke<Snapshot>("retry_group_message",
        { groupId: arg, msgId: el.dataset.msg, resumeCommander: false, forceRetry: false }),
        { key: `grup:${arg}`, timeoutMs: 60_000 });
      if (r) applySnapshot(r);
      await drainQueue(`grup:${arg}`); return;
    }
    case "approval-direct": case "approval-grup": {
      const msgId = el.dataset.msg ?? "";
      const decision = el.dataset.decision ?? "";
      if (!msgId || !decision || isBusy(`approval:${msgId}`)) return;
      const inputText = drafts.get(`approval:${msgId}`)?.trim() || null;
      const r = await run("Mengirim persetujuan…", () =>
        act === "approval-grup"
          ? invoke<Snapshot>("resolve_group_approval",
              { groupId: arg, msgId, decision, inputText })
          : invoke<Snapshot>("resolve_direct_approval",
              { providerId: "muse", uuid: arg, msgId, decision }),
        { key: `approval:${msgId}`, timeoutMs: 60_000 });
      if (r) {
        drafts.delete(`approval:${msgId}`);
        applySnapshot(r);
        toast(decision.startsWith("deny")
          ? "Penolakan dikirim."
          : "Persetujuan dikirim — balasan dilanjutkan.");
      }
      return;
    }
    case "stop-direct": {
      // arg = id pesan bekerja; uuid akun dari layar chat saat ini.
      const uuid = screen.name === "chatPribadi" ? screen.uuid : "";
      if (!uuid) return;
      const r = await run("Menghentikan…", () => invoke<Snapshot>("cancel_direct_message",
        { providerId: "muse", uuid, msgId: arg }),
        { key: `pribadi:${uuid}`, timeoutMs: 30_000 });
      if (r) {
        applySnapshot(r);
        toast("Berhenti menunggu di aplikasi. Proses di server mungkin masih lanjut.");
      }
      await drainQueue(`pribadi:${uuid}`); return;
    }
    case "stop-grup": {
      const r = await run("Menghentikan…", () => invoke<Snapshot>("stop_group_relay",
        { groupId: arg }), { key: `grup:${arg}`, timeoutMs: 30_000 });
      if (r) {
        applySnapshot(r);
        toast("Berhenti menunggu di aplikasi. Proses di server mungkin masih lanjut.");
      }
      await drainQueue(`grup:${arg}`); return;
    }
    case "grup-mode-chat": {
      const g = groups().find((x) => x.id === arg);
      const mode = el.dataset.mode ?? "parallel";
      if (!g || g.workflowMode === mode) return;
      if (workingMsgs(g.messages).length > 0) {
        toast("Mode dikunci selama ronde berjalan. Tunggu selesai atau tekan Berhenti.");
        return;
      }
      const r = await run("Mengatur mode kerja…", () =>
        invoke<Snapshot>("update_group_workflow", {
          groupId: arg, workflowMode: mode,
          maxRelayHops: mode === "commander" ? 3 : 8,
          commander: mode === "commander" ? g.members[0] ?? null : null,
          crossMemberContext: true, allowRelayReturn: true, maxRevisitsPerMember: 2,
        }), { key: `grup:${arg}`, timeoutMs: 30_000 });
      if (r) { applySnapshot(r); toast(`Mode grup: ${workflowLabel(mode)}.`); }
      await drainQueue(`grup:${arg}`); return;
    }
    case "mention-chip": {
      // Ganti chip = ganti routing: bersihkan mention lama di draft
      // yang bisa mengalahkan chip.
      const g = groups().find((x) => x.id === arg);
      mentionTarget.set(arg, el.dataset.uuid || ALL_TARGET);
      persistTargets();
      const key = `chat:grup:${arg}`;
      if (g) drafts.set(key,
        stripKnownMentions(drafts.get(key) ?? "", memberNames(g)));
      persistDrafts();
      render(); return;
    }
    case "mention-pilih": {
      const chatKey = arg; const grupId = chatKey.slice(5);
      const uuid = el.dataset.uuid || ALL_TARGET;
      const g = groups().find((x) => x.id === grupId);
      mentionTarget.set(grupId, uuid);
      persistTargets();
      const key = `chat:${chatKey}`;
      // Hapus token @ yang sedang diketik + mention lama; picker
      // tidak menyisipkan @Nama ke teks.
      let draft = (drafts.get(key) ?? "").replace(/@[^\s@]*$/, "");
      if (g) draft = stripKnownMentions(draft, memberNames(g));
      drafts.set(key, draft);
      persistDrafts();
      mentionOpenFor = ""; render(); return;
    }
    case "menu-grup": {
      const g = groups().find((x) => x.id === arg);
      sheet = { kind: "konfirmasi", judul: `Hapus grup “${g?.name ?? ""}”?`,
        isi: "Grup beserta seluruh riwayat pesannya akan dihapus dari HP ini. Tindakan ini tidak bisa dibatalkan.",
        tombol: "Hapus grup", busyKey: `grup:${arg}`,
        aksi: () => void (async () => {
          const r = await run("Menghapus grup…", () =>
            invoke<Snapshot>("delete_group_chat", { groupId: arg }),
            { key: `grup:${arg}`, timeoutMs: 60_000 });
          closeSheet();
          if (r) { applySnapshot(r); toast("Grup dihapus."); go({ name: "grup" }); }
          render();
        })() };
      render(); return;
    }
    /* --- buat grup --- */
    case "grup-anggota":
      if (grupSelected.has(arg)) grupSelected.delete(arg); else grupSelected.add(arg);
      render(); return;
    case "grup-mode": grupMode = arg; render(); return;
    case "simpan-grup": {
      const nama = (drafts.get("grup-nama") ?? "").trim();
      if (!nama) { toast("Nama grup wajib diisi."); return; }
      if (grupSelected.size === 0) { toast("Pilih minimal satu anggota."); return; }
      const members = [...grupSelected].map((uuid) => ({ providerId: "muse", uuid }));
      const before = new Set(groups().map((g) => g.id));
      const created = await run("Membuat grup…", () =>
        invoke<Snapshot>("create_group_chat", { name: nama, members }));
      if (!created) return;
      applySnapshot(created);
      const baru = created.groupChats.find((g) => !before.has(g.id));
      if (baru) {
        const r = await run("Mengatur mode kerja…", () =>
          invoke<Snapshot>("update_group_workflow", {
            groupId: baru.id, workflowMode: grupMode,
            maxRelayHops: grupMode === "commander" ? 3 : 8,
            commander: grupMode === "commander" ? members[0] : null,
            crossMemberContext: true, allowRelayReturn: true, maxRevisitsPerMember: 2,
          }));
        if (r) { applySnapshot(r); toast("Grup dibuat."); }
        else toast("Grup dibuat, tetapi mode kerja gagal diatur. Periksa mode di dalam grup.");
        go({ name: "chatGrup", id: baru.id });
      } else {
        toast("Grup mungkin dibuat, tetapi tidak ditemukan. Periksa daftar grup.");
        go({ name: "grup" });
      }
      return;
    }
    /* --- pengaturan --- */
    case "buka-nama": sheet = { kind: "namaPengguna" }; render(); return;
    case "simpan-nama": {
      const nama = inputVal("s-nama").trim().replace(/\s+/g, " ").slice(0, 40);
      if (nama) localStorage.setItem("mh-nama-pengguna", nama);
      else localStorage.removeItem("mh-nama-pengguna");
      closeSheet(); toast(nama ? "Nama pengguna disimpan." : "Sapaan generik dipakai."); render(); return;
    }
    case "buka-tema": sheet = { kind: "tema" }; render(); return;
    case "pilih-tema":
      localStorage.setItem("mh-tema", arg); applyTheme(); closeSheet(); render(); return;
    case "toggle-notif": case "toggle-auto-approve": {
      const notifNext = act === "toggle-notif"
        ? !(snap?.settings?.replyNotificationEnabled ?? true)
        : snap?.settings?.replyNotificationEnabled ?? true;
      const autoNext = act === "toggle-auto-approve"
        ? !(snap?.settings?.autoApprove ?? false)
        : snap?.settings?.autoApprove ?? false;
      const r = await run("Menyimpan…", () => invoke<Snapshot>("update_app_settings", {
        minimizeToTray: true, globalShortcut: "", autoApprove: autoNext,
        replyNotificationEnabled: notifNext,
        replySoundEnabled: snap?.settings?.replySoundEnabled ?? true,
      }));
      if (r) {
        applySnapshot(r);
        toast(act === "toggle-auto-approve"
          ? autoNext
            ? "Setujui otomatis aktif. Permintaan berbahaya tetap meminta persetujuanmu."
            : "Setujui otomatis mati. Setiap permintaan akan bertanya dulu."
          : notifNext
            ? "Notifikasi aplikasi aktif. Izin sistem HP tetap menentukan tampil/tidaknya."
            : "Notifikasi aplikasi mati.");
      }
      return;
    }
    case "uji-notif": {
      try {
        await withBusy("Mengirim notifikasi uji…", () =>
          invoke("test_reply_notification", {
            enablePopup: true,
            enableSound: snap?.settings?.replySoundEnabled ?? true,
          }), { timeoutMs: 30_000 });
        toast("Notifikasi uji terkirim. Bila tidak tampil, periksa izin notifikasi di pengaturan perangkat.");
      } catch (e) {
        toast(`Notifikasi uji gagal — izin sistem mungkin ditolak. Periksa pengaturan perangkat. (${errorCode(e)})`);
      }
      return;
    }
    case "toggle-kunci":
      sheet = lock?.pinSet ? { kind: "matikanKunci" } : { kind: "buatPin" };
      sheetError = ""; render(); return;
    case "simpan-pin": {
      const pin = inputVal("s-pin"); const pin2 = inputVal("s-pin2");
      if (!/^\d{4,12}$/.test(pin)) { sheetError = "PIN harus 4–12 angka."; render(); return; }
      if (pin !== pin2) { sheetError = "PIN dan ulangannya tidak sama."; render(); return; }
      const bio = sheetBio;
      const r = await run("Mengaktifkan kunci…", () =>
        invoke<LockState>("set_app_pin", { pin, biometricEnabled: bio }));
      if (r) { lock = r; closeSheet(); toast("Kunci aplikasi aktif."); render(); }
      return;
    }
    case "matikan-pin": {
      const pin = inputVal("s-pin");
      if (!pin) { sheetError = "Masukkan PIN untuk verifikasi."; render(); return; }
      try {
        lock = await withBusy("Memverifikasi…", () =>
          invoke<LockState>("disable_app_lock", { pin }), { timeoutMs: 20_000 });
        closeSheet(); toast("Kunci aplikasi dimatikan. Data tetap terenkripsi."); render();
      } catch (err) { sheetError = errText(err); render(); }
      return;
    }
    case "matikan-bio": {
      try {
        lock = await withBusy("Memverifikasi…", () =>
          invoke<LockState>("disable_app_lock_biometric"), { timeoutMs: 60_000 });
        closeSheet(); toast("Kunci aplikasi dimatikan. Data tetap terenkripsi."); render();
      } catch (err) { sheetError = errText(err); render(); }
      return;
    }
    case "toggle-bio": {
      const r = await run("Menyimpan…", () => invoke<LockState>("set_biometric_enabled",
        { enabled: !(lock?.biometricEnabled ?? false) }));
      if (r) { lock = r; render(); } return;
    }
    case "kunci-sekarang": {
      const r = await run("Mengunci…", () => invoke<LockState>("lock_app"));
      if (r) {
        lock = r; lockMsg = "";
        closeSheet(); // kata sandi/PIN sheet tidak bertahan saat terkunci
        go({ name: "terkunci" });
      }
      return;
    }
    case "buka-backup": sheet = { kind: "backup" }; sheetError = ""; render(); return;
    case "buka-pulihkan":
      closeSheet();
      sheet = { kind: "pulihkan" }; sheetError = ""; render(); return;
    case "pilih-backup":
      document.querySelector<HTMLInputElement>("#file-backup")?.click(); return;
    case "pratinjau-backup": {
      const pass = inputVal("s-pass");
      if (!restoreContent) { sheetError = "Pilih berkas backup dulu."; render(); return; }
      if (!pass) { sheetError = "Masukkan kata sandi backup."; render(); return; }
      try {
        restorePreview = await withBusy("Memeriksa backup…", () =>
          invoke("preview_encrypted_backup",
            { content: restoreContent, password: pass }), { timeoutMs: 60_000 });
        sheetError = "";
      } catch (err) {
        restorePreview = null;
        sheetError = `Backup tidak bisa dibuka. Kata sandi salah atau berkas rusak. (${errorCode(err)})`;
      }
      render(); return;
    }
    case "pulihkan-gabung": case "pulihkan-timpa": {
      const mode = act === "pulihkan-timpa" ? "timpa" : "gabung";
      const pass = inputVal("s-pass");
      const r = await run("Memulihkan backup…", () =>
        invoke<Snapshot>("restore_encrypted_backup",
          { content: restoreContent, password: pass, mode }),
        { timeoutMs: 120_000 });
      if (r) {
        closeSheet();
        applySnapshot(r);
        toast("Backup dipulihkan. Login ulang tiap akun untuk melanjutkan.");
        go({ name: "beranda" });
      }
      return;
    }
    case "simpan-backup": {
      const pass = inputVal("s-pass"); const pass2 = inputVal("s-pass2");
      if (pass.length < 8) { sheetError = "Kata sandi minimal 8 karakter."; render(); return; }
      if (pass !== pass2) { sheetError = "Kata sandi dan ulangannya tidak sama."; render(); return; }
      const r = await run("Membuat backup…", () =>
        invoke<{ filename: string; savedPath: string }>("export_encrypted_backup", { password: pass }),
        { timeoutMs: 120_000 });
      if (r) { closeSheet(); toast(`Backup tersimpan: ${r.filename}`); render(); }
      return;
    }
    case "konfirmasi-ya":
      if (sheet?.kind === "konfirmasi") sheet.aksi(); return;
    case "tutup-sheet": closeSheet(); render(); return;
  }
}

/* ---------- boot ---------- */
function startCountdown(secs: number): void {
  lockCountdown = secs;
  window.clearInterval(countdownTimer);
  countdownTimer = window.setInterval(() => {
    lockCountdown -= 1;
    if (lockCountdown <= 0) { lockCountdown = 0; window.clearInterval(countdownTimer); }
    if (screen.name === "terkunci") render();
  }, 1000);
}
let persistedRestored = false;
// Tujuan klik notifikasi: payload backend {kind, providerId,
// accountUuid, groupId}. Navigasi hanya bila targetnya benar ada.
function openNotifTarget(t: typeof pendingNotifTarget): boolean {
  if (!t || !snap) return false;
  if (t.kind === "group" && t.groupId &&
      groups().some((g) => g.id === t.groupId)) {
    go({ name: "chatGrup", id: t.groupId }); return true;
  }
  if (t.kind === "direct" && t.accountUuid && accountBy(t.accountUuid)) {
    go({ name: "chatPribadi", uuid: t.accountUuid }); return true;
  }
  return false;
}
async function afterUnlock(): Promise<void> {
  try {
    await refresh();
    go(localStorage.getItem("mh-pernah-mulai") ? { name: "beranda" } : { name: "mulai" });
    if (!persistedRestored) {
      persistedRestored = true;
      const { attDropped, queuedChats } = restorePersisted();
      if (attDropped)
        toast(`${attDropped} pesan antre berlampiran dipulihkan sebagai draft — lampirkan ulang berkasnya sebelum mengirim.`);
      render();
      for (const chatKey of queuedChats) void drainQueue(chatKey);
    }
    // Klik notifikasi saat terkunci/boot: navigasi sesudah unlock.
    if (pendingNotifTarget) {
      const t = pendingNotifTarget; pendingNotifTarget = null;
      openNotifTarget(t);
    }
    // Kuota otomatis sekali per sesi sesudah unlock (boot tanpa
    // kunci juga lewat sini), senyap, hanya bila perlu.
    if (!quotaAutoSynced && quotaNeedsSync(accounts(), Date.now())) {
      quotaAutoSynced = true;
      void syncQuota(true);
    }
  } catch (e) {
    if (errorCode(e) === "MH-LOCK-01") { go({ name: "terkunci" }); return; }
    bootError = errText(e); go({ name: "boot" });
  }
}
async function boot(): Promise<void> {
  bootError = ""; screen = { name: "boot" }; render();
  try {
    lock = await withTimeout(invoke<LockState>("get_lock_state"), 12_000);
  } catch (e) {
    bootError = `Gagal memeriksa kunci aplikasi. ${errText(e)}`;
    render(); return;
  }
  if (lock.pinSet && lock.locked) {
    if ((lock.retryAfterSecs ?? 0) > 0) startCountdown(lock.retryAfterSecs!);
    go({ name: "terkunci" }); return;
  }
  await afterUnlock();
}
window.addEventListener("online", () => { online = true; render(); });
window.addEventListener("offline", () => { online = false; render(); });
// Aplikasi ke latar: kata sandi/PIN di sheet tidak dibiarkan di DOM.
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "hidden") clearSheetSecrets();
});
const uiReady = (): boolean =>
  screen.name !== "terkunci" && screen.name !== "boot" && !!snap;
void listen<Snapshot>("manager-state-changed", (e) => {
  if (uiReady()) applySnapshot(e.payload);
}).catch(() => undefined);
// K-1: patch pesan grup + teks streaming agar status/bilah/Berhenti
// tidak basi menunggu snapshot berikutnya. Render dikoaleskan per
// frame, bukan polling.
void listen<{ groupId: string; message: Msg }>(
  "manager-group-message-patch", (e) => {
    if (!uiReady() || !e.payload?.groupId || !e.payload?.message) return;
    const next = applyGroupMessagePatch(
      snap!.groupChats, e.payload.groupId, e.payload.message);
    if (next === snap!.groupChats) { scheduleRefresh(); return; }
    snap = { ...snap!, groupChats: next };
    const ids = patchedMsgIds.get(e.payload.groupId) ?? new Set<string>();
    ids.add(e.payload.message.id);
    patchedMsgIds.set(e.payload.groupId, ids);
    // Patch terminal render sinkron: status selesai tidak menunggu
    // frame berikutnya (rAF bisa tertahan saat WebView sibuk).
    if (TERMINAL_STATUSES.has(e.payload.message.status)) render();
    else scheduleRender();
  }).catch(() => undefined);
void listen<unknown>("manager-stream-text", (e) => {
  if (!uiReady()) return;
  // Payload backend: tuple [key, id, content]; terima juga bentuk objek.
  const p = e.payload as [string, string, string] |
    { key: string; id: string; content: string };
  const [key, id, content] = Array.isArray(p)
    ? p : [p?.key, p?.id, p?.content];
  if (!key || !id || typeof content !== "string") return;
  const next = applyStreamText(snap!.groupChats, key, id, content);
  if (next === snap!.groupChats) {
    // Target grup/pesan tak dikenal: snapshot mungkin tertinggal.
    // Potongan basi untuk target dikenal tidak memicu refresh.
    if (key.startsWith("group:")) {
      const g = snap!.groupChats.find((x) => x.id === key.slice(6));
      if (!g || !g.messages.some((m) => m.id === id)) scheduleRefresh();
    }
    return;
  }
  snap = { ...snap!, groupChats: next };
  if (key.startsWith("group:")) {
    const gid = key.slice(6);
    const ids = patchedMsgIds.get(gid) ?? new Set<string>();
    ids.add(id); patchedMsgIds.set(gid, ids);
  }
  scheduleRender();
}).catch(() => undefined);
// Klik notifikasi sistem: payload {kind, providerId, accountUuid,
// groupId}. Terkunci/boot = simpan, navigasi sesudah unlock.
void listen<{ kind?: string; accountUuid?: string | null;
  groupId?: string | null }>("notification-open-target", (e) => {
  if (!e.payload?.kind) return;
  if (uiReady()) openNotifTarget(e.payload);
  else pendingNotifTarget = e.payload;
}).catch(() => undefined);
applyTheme();
void boot();
