import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./styles.css";
import { ico, type IconName } from "./icons";
import {
  accountLabel, errorCode as chatErrorCode, errorText, quotaSyncMessage,
  quotaErrorLabel, groupMemberEligible, GROUP_MODE_DESC, loginViewBarVisible,
  clampPercent, tickState, workingLabel, roundProgress,
  ALL_TARGET, AUTO_TARGET, groupTargetPayload, workflowLabel, attachmentError,
  MAX_ATTACHMENTS, modeHint, findKnownMention, stripKnownMentions,
  isNewerSnapshot, applyGroupMessagePatch, applyStreamText,
  mergePatchedMessages, isSuperseded, senderUuidOf, submissionFingerprint,
  drainQueueLoop, quotaAgeLabel, quotaFreshness, quotaSyncTimeoutMs,
  TERMINAL_STATUSES, cleanSystemLabel, sanitizeNotice,
  safeBackgroundUrl, isUnknownProven, dropFirstFingerprint,
  queuedSendStaleReason, imageTooLarge, quotaNeedsSync,
  parseMuseOptions, renderMarkdown, stripMarkdown, berandaSummary, parseGithubRepo,
  activityClass,
  computerKindLabel, computerDetailError, computerStatusLabel,
  bridgeStatusLabel, remoteStatusLabel, normalizeBackupJadwal,
  expiryLabel, extensionConnLabel, pairingCodeError,
  normalizePairingRequests, normalizeRemoteSessions, normalizePairingCode,
  type PairingRequest,
  backupJadwalLabel, secTimeLabel, appendTranscript, speechErrorLabel,
  filterAccounts, filterNotes, noteError, NOTE_MAX_BODY, NOTE_MAX_TITLE,
  filterPalette, paletteNextIndex, backupAutoLabel,
} from "./chat_logic";
import { SKILL_CATALOG, SKILL_CATEGORIES, SKILL_CATALOG_DATE,
  skillInstallMessage, skillRemoveMessage } from "./skill_catalog";

const APP_VERSION = "0.9.48";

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
  avatarChoice?: string | null; // pilihan user per akun: "muse"|hewan; kosong = Muse standar
  quotaText?: string | null; quotaPercent?: number | null; quotaDetail?: QuotaDetail | null;
  quotaSyncedAtMs?: number | null; lightweightChat?: boolean;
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
  // Status eksplisit backend: activeAccount = webview committed +
  // ditampilkan; switchingAccount = masih memuat, belum tampil.
  switchingAccount?: { providerId: string; uuid: string } | null;
  // 0.9.43: akun yang webview loginnya dibuka eksplisit user dan
  // boleh foreground; null = tidak ada webview menutupi UI native.
  loginViewAccount?: { providerId: string; uuid: string } | null;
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
  | { name: "keamanan" } | { name: "tentang" }
  | { name: "akunTerhubung" } | { name: "catatan" };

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
let tugasTab: "semua" | "aktif" | "selesai" = "semua";
let grupCari = "";
// Tahap 4: akun terhubung, catatan lokal, palet perintah.
let terhubungCari = "";
let catatanList: Catatan[] | null = null; // null = belum terbaca backend
let catatanError = ""; let catatanLoading = false;
let catatanCari = "";
let catatanForm: { id: string | null; pin: boolean } | null = null;
let paletOpen = false; let paletQuery = ""; let paletIndex = 0;
// 0.9.35: panel akun buka-tutup (diingat), status maximize jendela,
// indikator tombol Muat ulang.
let sideTutup = localStorage.getItem("mh-panel-akun-tutup") === "1";
let winMax = false; let reloading = false; let remoteLoading = false;
const loginErrors = new Map<string, string>(); // error login per akun (banner + Coba lagi)
let paletReturn: { act: string; arg: string; keep: string } | null = null;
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
// 0.9.40 scroll chat: nempel bawah hanya bila user memang di bawah
// (<=100px) atau baru kirim sendiri. Baca riwayat di atas tidak
// ditarik pesan/stream baru; tombol "Pesan baru" yang mengantar turun.
let chatStick = true; let chatNewBelow = false;
let forceChatBottom = false; let lastChatKey = ""; let lastMsgSig = "";
// form profil (tambah/edit)
let formAvatar = ""; let formBg = ""; let formColor = "#3b3fd6";
let formAnimal = ""; let formBgColor = "";
let broadcastSelected = new Set<string>();
let broadcastRun: { at: number; uuids: string[]; prompt: string;
  base: Record<string, string> } | null = null;
let skillAccount = ""; let skillCari = "";
let skillTab: "katalog" | "terpasang" = "katalog";
let skillKategori = "Semua";
interface SkillRecord { uuid: string; repo: string; repoUrl: string;
  skill: string; status: string; at: number }
const skillRecords = (): SkillRecord[] =>
  lsGet<SkillRecord[]>("mh-skill-v1") ?? [];
const saveSkillRecords = (r: SkillRecord[]): void => { lsSet("mh-skill-v1", r); };
// Keamanan Tahap 3: status nyata dari backend, semua default mati di
// backend. Null = belum terbaca (saklar nonaktif, tidak dikarang mati).
interface ComputerUseStatus { enabled: boolean; platformSupported: boolean;
  pending: { id: string; kind: string; detail: string;
    createdAt: string | number; expiresAt?: string | number | null }[];
  audit: { id: string; kind: string; detail: string; decision: string;
    at: string | number }[] }
interface ExtensionBridgeStatus { enabled: boolean; listening: boolean;
  port: number | null; tokenHint: string | null; token?: string | null;
  connected?: boolean | null;
  lastHeartbeatAt?: string | number | null;
  lastSeenAt?: string | number | null }
interface RemoteAccessStatus { enabled: boolean; listening: boolean;
  address: string | null; tokenHint?: string | null; token?: string | null;
  // Kontrak backend Tahap 5 (tahap3.rs persis).
  scope?: string; pairingCode?: string | null;
  pairingCodeExpiresAt?: string | number | null;
  requests?: unknown; sessions?: unknown; activeSession?: boolean | null }
interface BackupAutoStatus { enabled: boolean; jadwal: "harian" | "mingguan";
  lastRunAt: number | null; nextRunAt: number | null;
  waitingPassword?: boolean;
  history: { at: number; ok: boolean; detail: string }[] }
interface Catatan { id: string; judul: string; isi: string; pin: boolean;
  createdAt: number; updatedAt: number }
let cuStatus: ComputerUseStatus | null = null;
let extStatus: ExtensionBridgeStatus | null = null;
let remoteStatus: RemoteAccessStatus | null = null;
let backupStatus: BackupAutoStatus | null = null;
let secError = ""; let secLoading = false;
let cuKind = "open_app";
// Pairing remote Tahap 5: kode hanya di memori; null = belum terbaca/
// belum dibuat. pairingError = status jujur "belum tersedia" bila
// command backend belum ada/gagal, panel lain tetap berfungsi.
let pairingCode: { code: string; expiresAt: string | number | null } | null = null;
let pairingRequests: PairingRequest[] | null = null;
let pairingError = "";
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
  "MH-KUOTA-04": "Sesi akun ditolak server saat mengambil kuota. Login lagi untuk menyinkronkan kuota.",
  "MH-KUOTA-05": "Server menolak permintaan kuota. Coba sinkronkan lagi nanti.",
  "MH-KUOTA-06": "Respons kuota dari server tidak terbaca. Data terakhir tetap ditampilkan.",
  "MH-KUOTA-07": "Jaringan lambat atau terputus saat mengambil kuota. Periksa koneksi lalu coba lagi.",
  "MH-KUOTA-08": "Cookie login akun belum terbaca, kuota belum bisa diambil. Buka chat akun lalu coba sinkronkan lagi.",
  "MH-LOGIN-01": "Jendela login Muse gagal dibuka tanpa keterangan dari backend. Tutup lalu buka lagi aplikasinya, lalu coba lagi.",
  "MH-LOGIN-02": "Jendela login Muse gagal dibuat di perangkat ini. Tutup lalu buka lagi aplikasinya, lalu coba lagi.",
  "MH-LOGIN-03": "Profil akun tidak terikat aman, login diblokir agar tidak tertukar akun. Tutup lalu buka lagi aplikasinya.",
  "MH-LOGIN-04": "Halaman login Muse gagal dibuka. Periksa koneksi lalu coba lagi.",
  "MH-LOGIN-05": "Sesi lama akun ini belum keluar. Tunggu sebentar lalu coba lagi.",
  "MH-LOGIN-06": "Jendela login Muse tidak pernah dibuat. Coba lagi dari tombol Login lagi.",
  "MH-LOGIN-07": "Profil akun ini masih dibersihkan sesudah logout. Tunggu sebentar lalu coba lagi.",
  "MH-LOGIN-08": "Akun tidak ditemukan di penyimpanan lokal.",
  "MH-LOGIN-09": "Folder profil akun tidak bisa dibuat. Periksa ruang penyimpanan lalu coba lagi.",
  "MH-LOGIN-10": "Halaman Muse sudah terbuka tetapi status login tidak terdeteksi. Chat bawaan ditampilkan; ketuk Coba lagi untuk membuka login lagi.",
  "MH-LOGIN-11": "Pemeriksaan status login Muse gagal berulang. Chat bawaan ditampilkan; ketuk Coba lagi untuk membuka login lagi.",
};
const errText = (e: unknown): string => {
  const c = errorCode(e);
  // 0.9.41: status HTTP persis ikut tampil, mis. (MH-KUOTA-05 HTTP 404).
  const label = quotaErrorLabel(e instanceof Error ? e.message : e) ?? c;
  return `${ERR_MSG[c] ?? "Terjadi kesalahan. Coba lagi."} (${label})`;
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


/* ---------- login: toast hanya sesudah backend konfirmasi tampil ----------
   0.9.36: switch_account bisa return saat webview masih memuat
   (switchingAccount) atau gagal diam-diam (notice, tanpa active).
   Tunggu status eksplisit activeAccount === akun ini, dengan timeout;
   gagal/timeout = banner error + Coba lagi, busy selalu reset. */
const sleepMs = (ms: number): Promise<void> =>
  new Promise((r) => window.setTimeout(r, ms));
function loginFailText(s: Snapshot, uuid: string): string {
  const ae = s.accountErrors?.find((x) => x.uuid === uuid);
  if (ae) return errText(ae.message);
  // 0.9.37: notice backend berkode MH-LOGIN-xx adalah penyebab
  // spesifik per jalur; tampilkan pesannya, jangan generik koneksi.
  const raw = (s.notice ?? "").trim();
  if (/^MH-LOGIN-\d+\b/.test(raw)) {
    const clean = sanitizeNotice(raw.replace(/^MH-LOGIN-\d+\s*/, "")) ?? "";
    return clean ? `${clean} (${errorCode(raw)})` : errText(raw);
  }
  const notice = sanitizeNotice(raw) ?? "";
  if (/login|jendela/i.test(notice)) return notice;
  return errText(new Error("MH-LOGIN-01"));
}
async function openLogin(uuid: string): Promise<boolean> {
  if (!uuid || isBusy(`akun:${uuid}`)) return false; // klik ulang tidak dobel
  pendingLoginUuid = uuid;
  loginErrors.delete(uuid);
  const wasLoggedOut = accountBy(uuid)?.authState !== "authenticated";
  const noticeBefore = snap?.notice ?? null;
  try {
    await withBusy("Membuka Muse\u2026", async () => {
      let s = await invoke<Snapshot>("switch_account",
        { providerId: "muse", uuid });
      applySnapshot(s);
      const deadline = Date.now() + 25_000;
      while (s.activeAccount?.uuid !== uuid) {
        if (s.notice !== noticeBefore &&
            /^MH-LOGIN-\d+\b/.test((s.notice ?? "").trim()))
          throw new Error(loginFailText(s, uuid));
        if (s.switchingAccount?.uuid !== uuid)
          throw new Error(loginFailText(s, uuid));
        if (Date.now() > deadline)
          throw new Error("Jendela login Muse belum muncul sesudah 25 detik. " +
            "Periksa koneksi lalu coba lagi.");
        await sleepMs(500);
        s = await invoke<Snapshot>("get_manager_state");
        applySnapshot(s);
      }
      return s;
    }, { key: `akun:${uuid}`, timeoutMs: 35_000 });
    if (accountBy(uuid)?.authState === "authenticated") {
      // Sesi terbukti (cookie/probe/URL): chat bawaan, webview
      // login disembunyikan backend. Bukan "jendela web terbuka".
      loginErrors.delete(uuid);
      pendingLoginUuid = "";
      screen = { name: "chatPribadi", uuid };
      toast("Terhubung — chat bawaan Muse Hub terbuka.");
    } else if (!loginErrors.has(uuid) && pendingLoginUuid === uuid) {
      // User belum pindah halaman/menutup selama webview memuat.
      pendingLoginUuid = "";
      toast(wasLoggedOut
        ? "Selesaikan login Muse di jendela yang terbuka."
        : "Jendela Muse terbuka. Tutup lewat tombol Tutup / Kembali.");
    }
    render();
    return true;
  } catch (e) {
    const raw = e instanceof Error ? e.message : String(e);
    loginErrors.set(uuid, isTimeout(e)
      ? "Jendela login Muse belum muncul. Periksa koneksi lalu coba lagi."
      : /^(Jendela login|Login|Sesi)/.test(raw) ? raw : errText(e));
    render();
    return false;
  }
}
function loginErrorHtml(uuid: string): string {
  const msg = loginErrors.get(uuid);
  if (!msg) return "";
  const busy = isBusy(`akun:${uuid}`);
  return `<div class="banner err" role="alert"><span class="grow">${esc(msg)}</span>
    <button class="btn sm" data-act="login-akun" data-arg="${esc(uuid)}"
      ${busy ? "disabled" : ""} aria-busy="${busy}">${busy
        ? esc(busyText(`akun:${uuid}`)) : "Coba lagi"}</button></div>`;
}

/* ---------- 0.9.43 webview login buka-tutup ----------
   Akar bug: navigasi UI manager tidak pernah memberi tahu backend,
   jadi webview login akun belum-login tetap foreground menutupi
   area utama saat pindah Beranda/Grup/Chat akun lain. Sekarang:
   - backend hanya menampilkan webview akun yang login view-nya
     dibuka eksplisit (switch_account) dan belum ditutup;
   - go() (semua pindah halaman), sheet/palet, dan tombol
     Tutup/Kembali memanggil hide_login_view: webview disembunyikan
     tanpa logout, tanpa menutup webview, sesi/progres login utuh;
   - Login lagi menampilkan lagi webview yang sama (warm pool);
   - bar Tutup ada di chrome Muse Hub di LUAR rect webview dan
     rect webview disinkronkan ke area di bawah bar, jadi tombol
     selalu terlihat dan tidak tertutup webview. */
const loginViewUuid = (): string =>
  snap?.loginViewAccount?.uuid || pendingLoginUuid || "";
async function hideLoginView(): Promise<boolean> {
  // 0.9.44: SELALU beri tahu backend, tanpa early-return dari
  // state frontend. Backend idempoten: park offscreen + hide
  // native, sesi utuh.
  // 0.9.45 AKAR bug Windows 0.9.43/0.9.44: command hide_login_view
  // tidak terdaftar di APP_COMMANDS build.rs + capability
  // manager.json, jadi invoke ini ditolak ACL Tauri sebelum masuk
  // backend dan catch lama menelannya — toast "ditutup" tampil,
  // login_view_key backend tidak pernah kosong, webview nempel.
  // Kini terdaftar; kegagalan invoke tidak lagi ditelan diam:
  // retry sekali, hasil boolean untuk toast jujur tombol Tutup.
  pendingLoginUuid = "";
  if (snap) snap = { ...snap, loginViewAccount: null }; // optimistis
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      const s = await withTimeout(invoke<Snapshot>("hide_login_view"), 10_000);
      applySnapshot(s);
      return true;
    } catch {
      if (attempt === 0) await sleepMs(250);
    }
  }
  return false;
}
function loginBarHtml(cls: string): string {
  const uuid = loginViewUuid();
  const a = uuid ? accountBy(uuid) : undefined;
  if (!a || !loginViewBarVisible(uuid, a.authState, a.lightweightChat))
    return "";
  return `<div class="login-bar ${cls}" role="region"
    aria-label="Jendela login Muse terbuka">
    <span class="grow"><b>Login Muse — ${esc(a.alias)}</b>
    <span class="desk-m">Selesaikan login di jendela Muse di bawah.
    Menutup tidak logout dan tidak menghapus sesi/progres login;
    buka lagi lewat tombol Login lagi akun ini.</span></span>
    <button class="desk-btn login-close" data-act="tutup-login"
      aria-label="Tutup jendela login ${esc(a.alias)} dan kembali">
      Tutup / Kembali</button></div>`;
}
// Sinkronkan rect webview akun ke area desk-main di bawah chrome
// (desk-head + bar login): webview tidak menutupi sidebar, bar
// atas, maupun tombol Tutup. Hanya desktop >=900px; Android
// memakai activity login sendiri dan tidak diubah.
let lastLayoutRect = "";
function syncDesktopLayout(): void {
  if (!window.matchMedia("(min-width: 900px)").matches) return;
  const main = app.querySelector<HTMLElement>(".desk-main");
  const scroll = app.querySelector<HTMLElement>(".desk-scroll");
  if (!main || !scroll) return;
  const m = main.getBoundingClientRect();
  const bar = app.querySelector<HTMLElement>(".desk-main .login-bar");
  const top = bar ? bar.getBoundingClientRect().bottom
    : scroll.getBoundingClientRect().top;
  const rect = {
    width: Math.round(m.left + 1), topOffset: Math.ceil(top),
    rightInset: Math.round(window.innerWidth - m.right + 1),
    bottomInset: Math.round(window.innerHeight - m.bottom + 1),
    viewportWidth: window.innerWidth, viewportHeight: window.innerHeight,
  };
  const key = JSON.stringify(rect);
  if (key === lastLayoutRect) return;
  lastLayoutRect = key;
  void withTimeout(invoke("set_desktop_left_pane_width", rect), 10_000)
    .catch(() => { lastLayoutRect = ""; });
}
window.addEventListener("resize", () => syncDesktopLayout());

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
// 0.9.42 avatar: standar = avatar Muse (tanda dua lingkaran),
// user bisa pilih sendiri per akun (hewan / unggahan sendiri).
// Foto profil akun (avatarUrl hasil deteksi Muse) TIDAK dipakai
// di mana pun; profileAvatarUrl hanya unggahan user dari form.
const museAvatarSvg = (size = 37): string =>
  `<svg width="${size}" height="${size}" viewBox="0 0 64 64" aria-hidden="true">` +
  `<rect width="64" height="64" rx="14" fill="#1d4fc7"/>` +
  `<circle cx="25" cy="32" r="13" fill="rgba(255,255,255,.28)" stroke="#fff" stroke-width="4"/>` +
  `<circle cx="40" cy="32" r="13" fill="none" stroke="#fff" stroke-width="4"/></svg>`;
function avatarInner(a: Account, size = 37): string {
  const choice = (a.avatarChoice ?? "").trim();
  if (choice === "unggah" || (!choice && safeImg(a.profileAvatarUrl)))
    return `<img src="${esc(safeImg(a.profileAvatarUrl))}" alt="" />`;
  if (AVATAR_ANIMALS.includes(choice)) return animalSvg(choice, size);
  return museAvatarSvg(size);
}
function avatarHtml(a: Account, cls = ""): string {
  const size = cls.includes("lg") ? 68 : cls.includes("sm") ? 28 : 38;
  return `<span class="avatar ${cls}" aria-hidden="true">${avatarInner(a, size)}</span>`;
}

// Ikon + avatar hewan disalin dari HTML acuan desain (path persis),
// dipakai shell desktop; ikon mobile tetap dari icons.ts.
const REF_ICONS: Record<string, string> = {
  sun: "M12 8a4 4 0 100 8 4 4 0 000-8M12 2v3M12 19v3M2 12h3M19 12h3M5 5l2 2M17 17l2 2M19 5l-2 2M7 17l-2 2",
  moon: "M20 14A8 8 0 1110 4a7 7 0 0010 10z",
  monitor: "M3 4h18v12H3zM8 21h8M12 16v5",
  home: "M3 11l9-8 9 8v10H3z",
  chat: "M4 5h16v11H9l-5 4z",
  grup: "M8 11a3 3 0 100-6 3 3 0 000 6zM17 11a3 3 0 100-6M2 20c0-6 12-6 12 0M16 15c4 0 6 2 6 5",
  broadcast: "M4 10v4l12 5V5zM19 9v6",
  aktivitas: "M3 12h4l3-8 4 16 3-8h4",
  skill: "M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 17h6M17 14v6",
  keamanan: "M12 3l8 3v6c0 5-8 9-8 9s-8-4-8-9V6z",
  pengaturan: "M4 7h16M4 17h16M9 4v6M15 14v6",
  lampirkan: "M8 12l7-7a4 4 0 016 6l-9 9a5 5 0 01-7-7l8-8",
  mik: "M9 6a3 3 0 016 0v5a3 3 0 01-6 0zM5 11a7 7 0 0014 0M12 18v3",
  cek: "M5 12l5 5 9-10",
  jam: "M12 3a9 9 0 100 18 9 9 0 000-18M12 7v5l3 2",
};
const refIco = (name: string, size = 22): string =>
  `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" aria-hidden="true"><path d="${REF_ICONS[name]}"/></svg>`;
const ANIMAL_SVG: Record<string, string> = {
  Kucing: "<path d=\"M11 32L13 8l17 12zM53 32L51 8 34 20z\" fill=\"#f4a85c\"/><path d=\"M15 22l1-9 8 7zM49 22l-1-9-8 7z\" fill=\"#f8b8b8\"/><circle cx=\"32\" cy=\"37\" r=\"22\" fill=\"#f4a85c\" /><ellipse cx=\"32\" cy=\"45\" rx=\"11\" ry=\"8\" fill=\"#fff3e3\" /><circle cx=\"24\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"25\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"40\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"41\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"17\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><circle cx=\"47\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><path d=\"M29 40h6l-3 3z\" fill=\"#d9667a\"/><path d=\"M27 44q2.500 3 5 0q2.500 3 5 0\" fill=\"none\" stroke=\"#2b211d\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
  Anjing: "<circle cx=\"32\" cy=\"36\" r=\"21\" fill=\"#dda66b\" /><ellipse cx=\"11\" cy=\"34\" rx=\"7\" ry=\"15\" fill=\"#8a5a36\" transform=\"rotate(15 11 34)\"/><ellipse cx=\"53\" cy=\"34\" rx=\"7\" ry=\"15\" fill=\"#8a5a36\" transform=\"rotate(-15 53 34)\"/><ellipse cx=\"32\" cy=\"45\" rx=\"12\" ry=\"9\" fill=\"#f8e8d0\" /><circle cx=\"24\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"25\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"40\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"41\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"17\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><circle cx=\"47\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><ellipse cx=\"32\" cy=\"41\" rx=\"4\" ry=\"3\" fill=\"#2b211d\" /><ellipse cx=\"32\" cy=\"51\" rx=\"3\" ry=\"3.5\" fill=\"#f2798a\" /><path d=\"M27 46q2.500 3 5 0q2.500 3 5 0\" fill=\"none\" stroke=\"#2b211d\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
  Jerapah: "<path d=\"M22 8h3v12h-3zM39 8h3v12h-3z\" fill=\"#b9772f\"/><circle cx=\"23.5\" cy=\"8\" r=\"3.5\" fill=\"#7a4a22\" /><circle cx=\"40.5\" cy=\"8\" r=\"3.5\" fill=\"#7a4a22\" /><ellipse cx=\"12\" cy=\"27\" rx=\"8\" ry=\"5\" fill=\"#f6c945\" /><ellipse cx=\"52\" cy=\"27\" rx=\"8\" ry=\"5\" fill=\"#f6c945\" /><ellipse cx=\"32\" cy=\"36\" rx=\"18\" ry=\"21\" fill=\"#f6c945\" /><circle cx=\"21\" cy=\"23\" r=\"4\" fill=\"#c9822f\" /><circle cx=\"43\" cy=\"24\" r=\"3\" fill=\"#c9822f\" /><circle cx=\"32\" cy=\"21\" r=\"2.5\" fill=\"#c9822f\" /><ellipse cx=\"32\" cy=\"48\" rx=\"14\" ry=\"10\" fill=\"#f8e4b5\" /><circle cx=\"24\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"25\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"40\" cy=\"34\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"41\" cy=\"33\" r=\"1\" fill=\"#fff\" /><circle cx=\"17\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><circle cx=\"47\" cy=\"42\" r=\"3.5\" fill=\"#f59ca9\" /><circle cx=\"27\" cy=\"46\" r=\"1.5\" fill=\"#7a4a22\" /><circle cx=\"37\" cy=\"46\" r=\"1.5\" fill=\"#7a4a22\" /><path d=\"M27 51q2.500 3 5 0q2.500 3 5 0\" fill=\"none\" stroke=\"#2b211d\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
  Kelinci: "<ellipse cx=\"23\" cy=\"15\" rx=\"6\" ry=\"15\" fill=\"#fbf7f5\" stroke=\"#6b4f3f\" stroke-width=\"1.2\"/><ellipse cx=\"41\" cy=\"15\" rx=\"6\" ry=\"15\" fill=\"#fbf7f5\" stroke=\"#6b4f3f\" stroke-width=\"1.2\"/><ellipse cx=\"23\" cy=\"15\" rx=\"2.5\" ry=\"10\" fill=\"#f8b8c0\" /><ellipse cx=\"41\" cy=\"15\" rx=\"2.5\" ry=\"10\" fill=\"#f8b8c0\" /><circle cx=\"32\" cy=\"40\" r=\"20\" fill=\"#fbf7f5\" stroke=\"#6b4f3f\" stroke-width=\"1.2\"/><circle cx=\"24\" cy=\"37\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"25\" cy=\"36\" r=\"1\" fill=\"#fff\" /><circle cx=\"40\" cy=\"37\" r=\"3\" fill=\"#2b211d\" /><circle cx=\"41\" cy=\"36\" r=\"1\" fill=\"#fff\" /><circle cx=\"17\" cy=\"45\" r=\"3.5\" fill=\"#f59ca9\" /><circle cx=\"47\" cy=\"45\" r=\"3.5\" fill=\"#f59ca9\" /><ellipse cx=\"32\" cy=\"43\" rx=\"2.5\" ry=\"2\" fill=\"#d9667a\" /><path d=\"M27 46q2.500 3 5 0q2.500 3 5 0\" fill=\"none\" stroke=\"#2b211d\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
  Panda: "<circle cx=\"15\" cy=\"18\" r=\"9\" fill=\"#2b2b30\" /><circle cx=\"49\" cy=\"18\" r=\"9\" fill=\"#2b2b30\" /><circle cx=\"32\" cy=\"36\" r=\"22\" fill=\"#fff\" stroke=\"#6b4f3f\" stroke-width=\"1.2\"/><ellipse cx=\"23\" cy=\"34\" rx=\"6.5\" ry=\"8\" fill=\"#2b2b30\" transform=\"rotate(35 23 34)\"/><ellipse cx=\"41\" cy=\"34\" rx=\"6.5\" ry=\"8\" fill=\"#2b2b30\" transform=\"rotate(-35 41 34)\"/><circle cx=\"24\" cy=\"33\" r=\"2.5\" fill=\"#fff\" /><circle cx=\"40\" cy=\"33\" r=\"2.5\" fill=\"#fff\" /><ellipse cx=\"32\" cy=\"43\" rx=\"4\" ry=\"3\" fill=\"#2b2b30\" /><path d=\"M27 47q2.500 3 5 0q2.500 3 5 0\" fill=\"none\" stroke=\"#2b211d\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
  Katak: "<circle cx=\"19\" cy=\"21\" r=\"11\" fill=\"#8fcf6a\" /><circle cx=\"45\" cy=\"21\" r=\"11\" fill=\"#8fcf6a\" /><ellipse cx=\"32\" cy=\"39\" rx=\"24\" ry=\"18\" fill=\"#8fcf6a\" /><circle cx=\"19\" cy=\"21\" r=\"7\" fill=\"#fff\" /><circle cx=\"45\" cy=\"21\" r=\"7\" fill=\"#fff\" /><circle cx=\"19\" cy=\"22\" r=\"3.5\" fill=\"#2b211d\" /><circle cx=\"45\" cy=\"22\" r=\"3.5\" fill=\"#2b211d\" /><circle cx=\"15\" cy=\"41\" r=\"4\" fill=\"#f59ca9\" /><circle cx=\"49\" cy=\"41\" r=\"4\" fill=\"#f59ca9\" /><path d=\"M22 43q10 9 20 0\" fill=\"none\" stroke=\"#2b4a1d\" stroke-width=\"2\" stroke-linecap=\"round\"/>",
};
const ANIMAL_BGS = ["#dbe7fb", "#dcead9", "#e8e1f6", "#f3ead9", "#e6e8ee", "#d9f2e4"];
const animalSvg = (name: string, size = 37): string =>
  `<svg width="${size}" height="${size}" viewBox="0 0 64 64" aria-hidden="true">${ANIMAL_SVG[name] ?? ANIMAL_SVG.Kucing}</svg>`;
// Avatar desktop: sama persis avatarHtml (Muse standar / pilihan
// user per akun), foto profil akun tidak pernah dipakai.
function deskAvatarHtml(a: Account, cls = ""): string {
  const size = cls.includes("lg") ? 72 : cls.includes("md") ? 44
    : cls.includes("xs") ? 23 : cls.includes("sm") ? 29 : 36;
  const choice = (a.avatarChoice ?? "").trim();
  const bg = AVATAR_ANIMALS.includes(choice)
    ? ANIMAL_BGS[AVATAR_ANIMALS.indexOf(choice)] : "#dbe7fb";
  return `<span class="desk-av ${cls}" style="background:${bg}" aria-hidden="true">${
    avatarInner(a, size)}</span>`;
}
const deskStatus = (a: Account): string =>
  isWorking(a) ? "Sedang bekerja" : a.authState === "authenticated" ? "Terhubung"
  : a.authState === "logged_out" ? "Belum login" : "Status belum diketahui";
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
  // Eskalasi MH-LOGIN-10/11 sudah jadi banner err + Coba lagi.
  if (/^MH-LOGIN-1[01]\b/.test(raw.trim())) return "";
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
  `<main class="page ${tab ? "" : "no-nav"}">${loginBarHtml("mob-only")}${offlineBanner()}${noticeHtml()}${inner}</main>${tab ? navHtml(tab) : ""}`;


/* ---------- kerangka desktop (acuan desain final, >=900px) ----------
   Shell yang sama membungkus semua layar; di lebar mobile chrome
   desktop disembunyikan CSS sehingga Android tidak berubah.
   Tombol tanpa fungsi nyata tidak ditampilkan. */
function desktopActiveKey(): string {
  switch (screen.name) {
    case "akun": case "tambahAkun": case "editProfil":
    case "detailAkun": case "chatPribadi": return "chat";
    case "grup": case "buatGrup": case "chatGrup": return "grup";
    case "broadcast": return "broadcast";
    case "tugas": return "aktivitas";
    case "skill": return "skill";
    case "keamanan": return "keamanan";
    case "akunTerhubung": return "akunterhubung";
    case "catatan": return "catatan";
    case "pengaturan": case "tentang": return "pengaturan";
    default: return "beranda";
  }
}
const usedPct = (a: Account): number | null =>
  a.quotaPercent != null ? clampPercent(100 - a.quotaPercent) : null;
const quotaBarRow = (a: Account): string => {
  const u = usedPct(a);
  return `<div><div class="desk-r"><b class="grow ellipsis">${esc(a.alias)}</b>
    <span class="desk-m">${u != null ? `${u}% terpakai` : "belum diketahui"}</span></div>
    <div class="desk-bar"><i style="width:${u ?? 0}%"></i></div></div>`;
};
function mingguIniHtml(): string {
  const list = accounts();
  return `<section class="desk-k desk-col desk-week" aria-label="Minggu ini">
    <h3>Minggu ini</h3>
    <p class="desk-m">Token minggu ini belum diketahui · reset mingguan</p>
    ${list.length ? list.map(quotaBarRow).join("")
      : `<p class="desk-m">Belum ada akun.</p>`}
  </section>`;
}
function desktopSidebarHtml(): string {
  const list = accounts();
  if (screen.name === "beranda") {
    const today = new Date(); today.setHours(0, 0, 0, 0);
    const t0 = today.getTime();
    const countSince = (msgs: Msg[]) => msgs.filter((m) =>
      m.role === "user" && (m.createdAtMs ?? 0) >= t0).length;
    const chatN = list.reduce((n, a) => n + countSince(directMsgs(a.uuid)), 0);
    const grupN = groups().reduce((n, g) => n + countSince(g.messages), 0);
    const total = chatN + grupN;
    const jenis = (label: string, n: number): string => {
      const pct = total ? Math.round((n / total) * 100) : 0;
      return `<div><div class="desk-r"><b class="grow">${label}</b>
        <span class="desk-m">${total ? `${pct}% · ${n} pesan` : "belum ada pesan"}</span></div>
        <div class="desk-bar"><i style="width:${pct}%"></i></div></div>`;
    };
    return `<aside class="desk-side ${sideTutup ? "tutup" : ""}" aria-label="Statistik pemakaian">
      <h3>Statistik pemakaian</h3>
      <p class="desk-m">Muse hanya memberi persentase kuota, bukan jumlah token.</p>
      <div class="desk-k desk-r"><span class="grow"><b>—</b> <span class="desk-m">token hari ini</span></span>
        <span><b>—</b> <span class="desk-m">minggu ini</span></span></div>
      <div class="desk-k desk-col"><h3>Kuota per akun</h3>
        ${list.length ? list.map(quotaBarRow).join("")
          : `<p class="desk-m">Belum ada akun.</p>`}</div>
      <div class="desk-k desk-col"><h3>Pemakaian per jenis</h3>
        ${jenis("Chat", chatN)}${jenis("Grup", grupN)}
        <div><div class="desk-r"><b class="grow">Broadcast</b>
          <span class="desk-m">belum diketahui</span></div>
          <div class="desk-bar"><i style="width:0%"></i></div></div>
      </div>
    </aside>`;
  }
  if (screen.name === "grup" || screen.name === "buatGrup" || screen.name === "chatGrup") {
    const curGrupId = screen.name === "chatGrup" ? screen.id : "";
    const q = grupCari.trim().toLowerCase();
    const gs = groups().filter((g) => !q || g.name.toLowerCase().includes(q));
    return `<aside class="desk-side ${sideTutup ? "tutup" : ""}" aria-label="Daftar grup">
      <div class="desk-r desk-nowrap">
        <input class="desk-search" type="search" placeholder="Cari grup" data-keep="grup-cari"
          value="${esc(grupCari)}" aria-label="Cari grup" />
        <button class="desk-btn desk-plus" data-act="nav" data-arg="buatGrup" aria-label="Tambah">+</button>
      </div>
      <div class="desk-accts">${gs.length ? gs.map((g) => {
        const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
        const on = curGrupId === g.id;
        const initials = g.name.split(/\s+/).slice(0, 2).map((w) => w[0] ?? "").join("").toUpperCase() || "?";
        return `<button class="desk-acct ${on ? "on" : ""}" data-act="chat-grup"
          data-arg="${esc(g.id)}" aria-current="${on ? "page" : "false"}">
          <span class="desk-av desk-av-txt" aria-hidden="true">${esc(initials)}</span>
          <span class="grow"><b class="ellipsis desk-block">${esc(g.name)}</b>
          <span class="desk-m ellipsis desk-block">${members.length} akun · ${esc(workflowLabel(g.workflowMode))}</span></span></button>`;
      }).join("") : `<div class="desk-k desk-col"><b>${groups().length ? "Tidak ada grup yang cocok" : "Belum ada grup"}</b>
        <p class="desk-m">Buat grup untuk mengobrol dengan beberapa akun sekaligus.</p>
        <button class="desk-btn desk-btn-blue" data-act="nav" data-arg="buatGrup">+ Buat grup</button></div>`}
      </div>
      ${mingguIniHtml()}
    </aside>`;
  }
  const curUuid = (screen.name === "chatPribadi" || screen.name === "detailAkun" ||
    screen.name === "editProfil") ? screen.uuid : "";
  const q = akunCari.trim().toLowerCase();
  const shown = list.filter((a) =>
    (akunFilter === "semua" ||
      (akunFilter === "terhubung" && a.authState === "authenticated") ||
      (akunFilter === "belum" && a.authState !== "authenticated")) &&
    (!q || a.alias.toLowerCase().includes(q) || (a.role ?? "").toLowerCase().includes(q) ||
      (a.accountEmail ?? "").toLowerCase().includes(q)));
  const nextFilter = akunFilter === "semua" ? "terhubung"
    : akunFilter === "terhubung" ? "belum" : "semua";
  return `<aside class="desk-side ${sideTutup ? "tutup" : ""}" aria-label="Akun dan kuota">
    <div class="desk-r desk-nowrap">
      <input class="desk-search" type="search" placeholder="Cari akun" data-keep="akun-cari"
        value="${esc(akunCari)}" aria-label="Cari akun" />
      <button class="desk-btn ${akunFilter !== "semua" ? "on" : ""}" data-act="akun-filter"
        data-arg="${nextFilter}" title="Filter: ${akunFilter === "semua" ? "semua akun"
          : akunFilter === "terhubung" ? "terhubung" : "belum login"} — ketuk untuk mengganti">Filter</button>
      <button class="desk-btn desk-plus" data-act="nav" data-arg="tambahAkun" aria-label="Tambah">+</button>
    </div>
    <div class="desk-accts">${shown.length ? shown.map((a) => {
      const st = statusOf(a);
      const pct = a.quotaPercent != null ? clampPercent(a.quotaPercent) : null;
      const act = a.authState === "authenticated" ? "chat-akun" : "detail-akun";
      const on = curUuid === a.uuid;
      return `<button class="desk-acct ${on ? "on" : ""}" data-act="${act}"
        data-arg="${esc(a.uuid)}" aria-current="${on ? "page" : "false"}">
        ${deskAvatarHtml(a)}
        <span class="grow"><b class="ellipsis desk-block">${esc(a.alias)}</b>
        <span class="desk-m ellipsis desk-block"><span class="dot ${st.cls} desk-dot" aria-hidden="true"></span> ${esc([deskStatus(a), a.role].filter(Boolean).join(" · "))}</span>
        ${pct != null ? `<span class="desk-bar" role="img" aria-label="Sisa kuota ${pct}%"><i style="width:${pct}%"></i></span>` : ""}
        <span class="desk-m ellipsis desk-block">${pct != null ? `Sisa kuota ${pct}%` : "Sisa kuota: belum diketahui"}</span></span></button>`;
    }).join("") : `<div class="desk-k desk-col"><b>${list.length ? "Tidak ada akun yang cocok" : "Belum ada akun"}</b>
      <p class="desk-m">${list.length ? "Coba kata kunci atau filter lain."
        : "Tambahkan akun Muse pertamamu. Sesi tiap akun terpisah dan terenkripsi di perangkat ini."}</p>
      <button class="desk-btn desk-btn-blue" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button></div>`}
    </div>
    ${mingguIniHtml()}
  </aside>`;
}
function deskHeadHtml(): { title: string; sub: string } {
  switch (screen.name) {
    case "beranda": return { title: "Beranda", sub: "" };
    case "akun": case "tambahAkun": case "editProfil":
      return { title: "Chat", sub: accounts().length ? "" : "Belum ada akun" };
    case "detailAkun": { const a = accountBy(screen.uuid);
      return { title: a?.alias ?? "Chat", sub: a ? deskStatus(a) : "" }; }
    case "chatPribadi": { const a = accountBy(screen.uuid);
      const u = a ? usedPct(a) : null;
      return { title: a?.alias ?? "Chat",
        sub: a ? `Muse · ${u != null ? `kuota terpakai ${u}%` : "kuota belum diketahui"}` : "" }; }
    case "grup": case "buatGrup":
      return { title: "Grup", sub: groups().length ? "" : "Belum ada grup" };
    case "chatGrup": { const gid = screen.id; const g = groups().find((x) => x.id === gid);
      const ronde = g?.messages.filter((m) => m.role === "user").length ?? 0;
      return { title: g?.name ?? "Grup", sub: g
        ? `${workflowLabel(g.workflowMode)} · ronde ${ronde} · ${g.members.length} akun` : "" }; }
    case "broadcast": return { title: "Broadcast", sub: "Satu prompt, banyak akun" };
    case "tugas": return { title: "Aktivitas", sub: "Hari ini" };
    case "skill": return { title: "Skill", sub: "Per repo GitHub" };
    case "keamanan": return { title: "Keamanan", sub: "Data lokal" };
    case "akunTerhubung": return { title: "Akun Terhubung",
      sub: accounts().length ? `${accounts().filter((a) =>
        a.authState === "authenticated").length}/${accounts().length} terhubung`
        : "Belum ada akun" };
    case "catatan": return { title: "Catatan",
      sub: "Lokal terenkripsi, tanpa sinkronisasi" };
    case "pengaturan": case "tentang": return { title: "Pengaturan", sub: "" };
    default: return { title: "Muse Hub", sub: "" };
  }
}
function desktopShellHtml(inner: string): string {
  if (screen.name === "boot" || screen.name === "mulai" || screen.name === "terkunci")
    return inner;
  const active = desktopActiveKey();
  const tema = themeMode();
  const rail = (target: string, icon: string, label: string): string =>
    `<button data-act="nav" data-arg="${target}" class="${active === label.toLowerCase() ? "on" : ""}"
      aria-label="${label}" title="${label}"
      aria-current="${active === label.toLowerCase() ? "page" : "false"}">${refIco(icon, 19)}<span class="rail-lbl">${label}</span></button>`;
  const themeBtn = (mode: ThemeMode, icon: string, label: string): string =>
    `<button data-act="pilih-tema" data-arg="${mode}" class="desk-btn desk-theme ${tema === mode ? "on" : ""}"
      aria-label="${label}" title="${label}" aria-pressed="${tema === mode}">${refIco(icon, 18)}</button>`;
  const head = deskHeadHtml();
  const winIco = (d: string): string =>
    `<svg width="11" height="11" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true"><path d="${d}"/></svg>`;
  return `<div class="desk-shell">
    <header class="desk-top" data-tauri-drag-region>
      <h2 class="desk-brand" data-tauri-drag-region>Muse Hub</h2>
      <button class="desk-btn ${screen.name === "akunTerhubung" ? "on" : ""}"
        data-act="nav" data-arg="akunTerhubung"
        aria-current="${screen.name === "akunTerhubung" ? "page" : "false"}">Akun Terhubung</button>
      <button class="desk-btn ${screen.name === "catatan" ? "on" : ""}"
        data-act="nav" data-arg="catatan"
        aria-current="${screen.name === "catatan" ? "page" : "false"}">Catatan</button>
      <span class="grow" data-tauri-drag-region></span>
      <button class="desk-btn" data-act="buka-palet" aria-haspopup="dialog"
        aria-expanded="${paletOpen}" title="Palet perintah (Ctrl K)">Perintah&nbsp; Ctrl K</button>
      ${themeBtn("terang", "sun", "Tema terang")}${themeBtn("gelap", "moon", "Tema gelap")}${themeBtn("sistem", "monitor", "Ikuti sistem")}
      <span class="win-ctl" role="group" aria-label="Kontrol jendela">
        <button class="win-btn" data-act="win-min" aria-label="Minimize" title="Minimize">${winIco("M1 6h10")}</button>
        <button class="win-btn" data-act="win-max" aria-label="${winMax ? "Restore" : "Maximize"}" title="${winMax ? "Restore" : "Maximize"}">${winIco(winMax ? "M3.5 3.5h7v7h-7zM1.5 8.5v-7h7" : "M1.5 1.5h9v9h-9z")}</button>
        <button class="win-btn win-close" data-act="win-close" aria-label="Tutup" title="Tutup">${winIco("M1.5 1.5l9 9M10.5 1.5l-9 9")}</button>
      </span>
    </header>
    <div class="desk-body">
      <nav class="desk-rail" aria-label="Menu utama">
        ${rail("beranda", "home", "Beranda")}
        ${rail("akun", "chat", "Chat")}
        ${rail("grup", "grup", "Grup")}
        ${rail("broadcast", "broadcast", "Broadcast")}
        ${rail("tugas", "aktivitas", "Aktivitas")}
        <hr class="desk-rail-sep" />
        ${rail("skill", "skill", "Skill")}
        ${rail("keamanan", "keamanan", "Keamanan")}
        ${rail("pengaturan", "pengaturan", "Pengaturan")}
      </nav>
      ${desktopSidebarHtml()}
      <div class="desk-main">
        <div class="desk-head">
          <button class="desk-btn side-toggle" data-act="toggle-side"
            aria-expanded="${!sideTutup}" aria-label="${sideTutup ? "Buka panel daftar akun" : "Tutup panel daftar akun"}"
            title="${sideTutup ? "Buka panel daftar akun" : "Tutup panel daftar akun"}">${sideTutup ? "»" : "«"}</button>
          <h3>${esc(head.title)}</h3>
          ${head.sub ? `<span class="desk-m">${esc(head.sub)}</span>` : ""}
          <span class="grow"></span>
          <button class="desk-btn ${reloading ? "spin-ico" : ""}" data-act="muat-ulang"
            ${reloading ? "disabled" : ""} aria-busy="${reloading}" aria-live="polite"
            aria-label="${reloading ? "Sedang memuat ulang" : "Muat ulang"}">${ico("refresh")} ${reloading ? "Memuat ulang\u2026" : "Muat ulang"}</button>
        </div>
        ${loginBarHtml("desk-only")}
        <div class="desk-scroll">${inner}</div>
      </div>
    </div></div>`;
}

/* ---------- Beranda ---------- */
function berandaHtml(): string {
  const list = accounts();
  const bs = berandaSummary(list);
  const avg = bs.avg;
  const working = list.filter(isWorking).length;
  // Satu daftar pesan untuk persetujuan/terbaru/grafik: render
  // Beranda tidak mem-flatMap seluruh riwayat berulang kali.
  const allMsgs = [...groups().flatMap((g) =>
      g.messages.map((m) => ({ m, where: g.name }))),
    ...list.flatMap((a) => directMsgs(a.uuid)
      .map((m) => ({ m, where: a.alias })))];
  const approvals = allMsgs
    .filter((x) => x.m.status === "waiting_approval").length;
  const needLogin = list.find((a) => a.authState !== "authenticated");
  // Kuota Beranda persen saja dan hanya akun login: reset + umur
  // data akun logout tidak ikut dihitung, sama seperti rata-rata.
  const logged = list.filter((a) => a.authState === "authenticated");
  const resetLabel = logged.map((a) => cleanLabel(a.quotaDetail?.planSubtext))
    .find((x) => x && /reset|berakhir/i.test(x)) ?? "belum diketahui";
  const recent = allMsgs
    .filter((x) => x.m.createdAtMs && x.m.role !== "user")
    .sort((x, y) => (y.m.createdAtMs ?? 0) - (x.m.createdAtMs ?? 0)).slice(0, 6);
  const fresh = quotaFreshness(logged.map((a) => ({
    percent: a.quotaPercent, syncedAtMs: a.quotaSyncedAtMs })), Date.now());
  const syncing = isBusy("kuota");
  // Grafik 7 hari dari pesan terkirim nyata (bukan token karangan),
  // dihitung satu pass atas allMsgs.
  const dayStarts = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(); d.setHours(0, 0, 0, 0);
    d.setDate(d.getDate() - (6 - i)); return d;
  });
  const dayCounts = dayStarts.map(() => 0);
  for (const { m } of allMsgs) {
    if (m.role !== "user" || !m.createdAtMs) continue;
    const i = dayStarts.findIndex((d, j) => m.createdAtMs! >= d.getTime() &&
      (j === 6 || m.createdAtMs! < dayStarts[j + 1].getTime()));
    if (i >= 0 && m.createdAtMs < dayStarts[6].getTime() + 86_400_000)
      dayCounts[i] += 1;
  }
  const days = dayStarts.map((d, i) => ({
    label: d.toLocaleDateString("id-ID", { weekday: "short" }),
    n: dayCounts[i],
  }));
  const maxDay = Math.max(1, ...days.map((d) => d.n));
  const info = (icon: string, label: string, value: string, sub: string, act = "", arg = ""): string =>
    `<${act ? `button data-act="${act}" data-arg="${esc(arg)}"` : "div"} class="desk-k desk-r desk-nowrap info-card">
      <span class="desk-av desk-av-sm" aria-hidden="true">${refIco(icon, 18)}</span>
      <div class="grow"><p class="desk-m">${label}</p>
      <b class="info-val">${esc(value)}</b><p class="desk-m">${esc(sub)}</p></div></${act ? "button" : "div"}>`;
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
    <div class="desk-r beranda-head">
      <h1>Halo</h1>
      <button class="icon-btn mob-only ${syncing ? "spin-ico" : ""}" data-act="sync-kuota" aria-busy="${syncing}" aria-label="${syncing ? "Sedang menyinkronkan kuota" : "Sinkronkan kuota"}" ${syncing ? "disabled" : ""}>${ico("refresh")}</button>
      <button class="desk-btn desk-only ${syncing ? "spin-ico" : ""}" data-act="sync-kuota"
        aria-busy="${syncing}" ${syncing ? "disabled" : ""}
        aria-label="${syncing ? "Sedang menyinkronkan kuota" : "Sinkronkan kuota"}">${ico("refresh")} ${syncing ? "Menyinkronkan kuota\u2026" : "Sinkronkan kuota"}</button>
      <button class="desk-btn desk-btn-blue desk-only" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button>
      <button class="desk-btn desk-only" data-act="nav" data-arg="buatGrup">Buat grup</button>
    </div>
    <section class="desk-k token-card" aria-label="Penghitung token">
      <div class="desk-r"><h2 class="grow">Penghitung token</h2>
        <span class="desk-m">${avg != null
          ? `Rata-rata sisa dari ${bs.counted}/${bs.loggedIn} akun login · persentase saja`
          : "Persentase saja · belum ada data kuota"}</span></div>
      <div class="token-grid">
        <div class="donut" role="img" aria-label="${avg != null ? `Sisa token ${avg} persen` : "Sisa kuota belum diketahui"}"
          style="background:conic-gradient(#2563eb ${(avg ?? 0) * 3.6}deg,var(--line) 0)">
          <div class="donut-in"><div class="donut-pct">${avg != null ? avg + "%" : "—"}</div>
          <span class="desk-m">masih tersisa</span></div>
        </div>
        <div class="desk-col">
          <div class="token-3">
            <div class="desk-k"><p class="desk-m">Token punya</p>
              <div class="token-num">—</div><p class="desk-m">belum diketahui</p></div>
            <div class="desk-k"><p class="desk-m">Sudah dipakai</p>
              <div class="token-num" style="color:#c2571a">${avg != null ? (100 - avg) + "%" : "—"}</div>${avg != null ? "" : `<p class="desk-m">belum diketahui</p>`}</div>
            <div class="desk-k"><p class="desk-m">Sisa</p>
              <div class="token-num" style="color:#178a55">${avg != null ? avg + "%" : "—"}</div>${avg != null ? "" : `<p class="desk-m">belum diketahui</p>`}</div>
          </div>
          <div class="token-info">
            ${info("jam", "Kuota reset", resetLabel, syncing ? "Menyinkronkan kuota…"
              : fresh.counted ? (fresh.unknownAge
                ? `Umur data ${fresh.unknownAge} akun tidak diketahui`
                : `Data tertua ${quotaAgeLabel(fresh.oldestMs, Date.now())}`)
              : "Belum ada data sinkron")}
            ${info("aktivitas", "Rata-rata per hari",
              `${Math.round(days.reduce((n, d) => n + d.n, 0) / 7)} pesan`, "7 hari terakhir")}
            ${info("chat", "Akun perlu login",
              needLogin ? needLogin.alias : "Tidak ada",
              needLogin ? "Ketuk untuk login lagi" : `${bs.loggedIn} akun terhubung`,
              needLogin ? "detail-akun" : "", needLogin?.uuid ?? "")}
            ${info("cek", "Menunggu persetujuan", `${approvals} tugas`,
              approvals ? "Periksa di Aktivitas" : "Tidak ada yang menunggu")}
          </div>
        </div>
      </div>
      <h3 style="margin-top:10px">Pesan terkirim 7 hari terakhir</h3>
      <div class="week-chart" role="img" aria-label="Pesan terkirim per hari: ${days.map((d) => `${d.label} ${d.n}`).join(", ")}">
        ${days.map((d) => `<div class="week-col">
          <div class="week-bar" style="height:${Math.max(6, Math.round((d.n / maxDay) * 78))}px"></div>
          <span class="desk-m">${esc(d.label)}<br />${d.n} pesan</span></div>`).join("")}
      </div>
    </section>
    <div class="summary-4">
      <div class="desk-k"><h2 class="summary-num">${avg != null ? avg + "%" : "—"}</h2>
        <p class="desk-m">Rata-rata sisa, ${bs.loggedIn} akun login</p></div>
      <div class="desk-k"><h2 class="summary-num">${list.length}</h2><p class="desk-m">Akun</p></div>
      <div class="desk-k"><h2 class="summary-num">${groups().length}</h2><p class="desk-m">Grup</p></div>
      <div class="desk-k"><h2 class="summary-num">${working}</h2><p class="desk-m">Sedang bekerja</p></div>
    </div>
    <section class="desk-k" aria-label="Aktivitas terbaru">
      <h3>Aktivitas terbaru</h3>
      ${recent.length ? `<div class="recent-grid">${recent.map(({ m, where }) => {
        const acc = senderAccount(m);
        return `<div class="desk-r desk-nowrap recent-row">
          ${acc ? deskAvatarHtml(acc, "desk-av-sm") : `<span class="desk-av desk-av-sm" aria-hidden="true">${refIco("cek", 18)}</span>`}
          <div class="grow"><b class="ellipsis desk-block">${esc(stripMarkdown(cleanContent(m.content ?? "").split("\n")[0]) || workingLabel(m.status, m.stageLabel))}</b>
          <div class="desk-m">${esc(where)} · ${esc(m.status === "waiting_approval" ? "menunggu persetujuan" : WORKING.has(m.status) ? "aktif" : "selesai")}<br />${esc(fmtTime(m.createdAtMs))}</div></div></div>`;
      }).join("")}</div>`
      : `<div class="desk-r desk-nowrap recent-row">
          <span class="desk-av desk-av-sm" aria-hidden="true">${refIco("aktivitas", 18)}</span>
          <div><b>Belum ada aktivitas</b>
          <div class="desk-m">Aktivitas chat dan grup akan muncul di sini.</div></div></div>`}
    </section>
    <div class="mob-only">
      <h2>Akun aktif</h2>
      ${list.length ? `<div class="stack">${aktif}</div>`
        : emptyHtml("user", "Belum ada akun", "Tambahkan akun Muse pertamamu untuk mulai mengobrol.")}
      <div class="actions">
        <button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button>
        <button class="btn soft" data-act="nav" data-arg="buatGrup">${ico("users")} Buat grup</button>
      </div>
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
    <div class="desk-chat-layout desk-only">
      <div class="desk-chat-col">
        <div class="desk-btn on" aria-current="page">Chat utama</div>
      </div>
      <div class="desk-chat-center">
        <div class="desk-chat-empty">
          <b>${accounts().length ? "Pilih akun di samping" : "Belum ada akun"}</b>
          <p class="desk-m">${accounts().length
            ? "Pilih akun terhubung di daftar samping untuk membuka chat utamanya."
            : "Tambahkan akun Muse pertamamu untuk mulai mengobrol."}</p>
          ${accounts().length ? "" : `<button class="desk-btn desk-btn-blue" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button>`}
        </div>
      </div>
      <div class="desk-profile">
        <span class="desk-av desk-av-lg" aria-hidden="true">${animalSvg("Kucing", 82)}</span>
        <h2>Belum ada akun</h2>
        <span class="desk-m">Tambahkan akun untuk melihat profilnya di sini.</span>
        <div class="desk-r desk-icon-row">
          <button class="desk-btn" data-act="nav" data-arg="keamanan" aria-label="Keamanan" title="Keamanan">${refIco("keamanan", 18)}</button>
        </div>
        <h3 class="desk-self-start">Hari ini</h3>
        <p class="desk-m desk-self-start">Belum ada aktivitas hari ini.</p>
      </div>
    </div>
    <div class="mob-only">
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
    <p style="margin-top:16px"><button class="btn block" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p></div>`,
    "akun");
}

/* ---------- Akun Terhubung (Tahap 4) ----------
   Daftar akun nyata dari snapshot saja: status, role, kuota persen.
   Klik akun terhubung membuka chatnya; belum login membuka detail. */
function akunTerhubungHtml(): string {
  const list = filterAccounts(accounts(), terhubungCari, akunFilter);
  const chip = (id: typeof akunFilter, label: string): string =>
    `<button class="chip ${akunFilter === id ? "on" : ""}" data-act="akun-filter" data-arg="${id}"
      aria-pressed="${akunFilter === id}">${label}</button>`;
  return page(`
    <div class="topbar mob-only">${backBtn("beranda")}<span class="title">Akun Terhubung</span></div>
    <div class="desk-r">
      <h1 class="grow">Akun Terhubung</h1>
      <button class="desk-btn desk-btn-blue" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button>
    </div>
    <p class="sub">Akun Muse yang tersimpan di perangkat ini beserta status dan sisa kuotanya.</p>
    <div style="margin-top:16px"><input class="search" type="search" placeholder="Cari akun…"
      data-keep="terhubung-cari" value="${esc(terhubungCari)}" aria-label="Cari akun terhubung" /></div>
    <div class="chips">${chip("semua", "Semua")}${chip("terhubung", "Terhubung")}${chip("belum", "Belum login")}</div>
    ${accounts().length === 0
      ? emptyHtml("user", "Belum ada akun terhubung",
          "Tambahkan akun Muse pertamamu untuk mulai mengobrol.",
          `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`)
      : list.length === 0
        ? emptyHtml("search", "Tidak ada akun yang cocok", "Coba kata kunci atau filter lain.")
        : `<div class="stack">${list.map((a) => {
            const st = statusOf(a); const err = accountError(a.uuid);
            const pct = a.quotaPercent != null ? clampPercent(a.quotaPercent) : null;
            const act = a.authState === "authenticated" ? "chat-akun" : "detail-akun";
            return `<button class="list-item" data-act="${act}" data-arg="${esc(a.uuid)}"
              aria-label="${esc(a.alias)} — ${esc(st.label)}${a.authState === "authenticated" ? ", buka chat" : ", buka detail"}">
              ${deskAvatarHtml(a)}
              <span class="grow"><span class="name ellipsis" style="display:block">${esc(a.alias)}</span>
              <span class="muted small ellipsis" style="display:block">${esc(
                [st.label, a.role].filter(Boolean).join(" · "))}</span>
              ${pct != null ? `<span class="desk-bar" role="img" aria-label="Sisa kuota ${pct}%"><i style="width:${pct}%"></i></span>` : ""}
              <span class="muted small ellipsis" style="display:block">${esc(quotaLabel(a))}</span>
              ${err ? `<span class="small" style="color:var(--danger);display:block">${esc(err)}</span>` : ""}</span>
              ${quotaWarn(a) ? `<span class="badge warn">Kuota hampir habis</span>` : ""}
              <span class="dot ${st.cls}" aria-hidden="true"></span>
              <span class="status-txt">${esc(st.label)}</span></button>`;
          }).join("")}</div>`}`);
}

/* ---------- Catatan lokal (Tahap 4) ----------
   CRUD + cari + pin. Isi disimpan backend terenkripsi AES-GCM kunci
   aplikasi di perangkat ini; tidak disinkronkan ke mana pun. */
async function loadCatatan(): Promise<void> {
  if (catatanLoading) return;
  catatanLoading = true; render();
  try {
    catatanList = await withTimeout(invoke<Catatan[]>("catatan_list"), 15_000);
    catatanError = "";
  } catch (e) {
    catatanError = `Catatan belum bisa dibaca dari backend. ${errText(e)}`;
  }
  catatanLoading = false; render();
}
function catatanHtml(): string {
  const busy = isBusy("catatan") || catatanLoading;
  const shown = catatanList ? filterNotes(catatanList, catatanCari) : [];
  const form = catatanForm ? `
    <section class="desk-k desk-col" aria-label="${catatanForm.id ? "Edit catatan" : "Catatan baru"}">
      <div class="field" style="margin:0"><label for="catatan-judul">Judul</label>
        <input id="catatan-judul" type="text" data-keep="catatan-judul"
          maxlength="${NOTE_MAX_TITLE}" autocomplete="off"
          value="${esc(drafts.get("catatan-judul") ?? "")}" /></div>
      <div class="field" style="margin:0"><label for="catatan-isi">Isi</label>
        <textarea id="catatan-isi" data-keep="catatan-isi" rows="6"
          maxlength="${NOTE_MAX_BODY}">${esc(drafts.get("catatan-isi") ?? "")}</textarea>
        <p class="hint">${(drafts.get("catatan-isi") ?? "").length.toLocaleString("id-ID")} / ${NOTE_MAX_BODY.toLocaleString("id-ID")} karakter</p></div>
      <div class="desk-r">
        <button class="desk-btn ${catatanForm.pin ? "on" : ""}" data-act="catatan-form-pin"
          aria-pressed="${catatanForm.pin}">${catatanForm.pin ? "Disematkan" : "Sematkan"}</button>
        <span class="grow"></span>
        <button class="desk-btn" data-act="catatan-batal" ${busy ? "disabled" : ""}>Batal</button>
        <button class="desk-btn desk-btn-blue" data-act="catatan-simpan" ${busy ? "disabled" : ""}>
          ${isBusy("catatan") ? esc(busyText("catatan")) : "Simpan catatan"}</button>
      </div>
    </section>` : "";
  return page(`
    <div class="topbar mob-only">${backBtn("beranda")}<span class="title">Catatan</span></div>
    <div class="desk-r">
      <h1 class="grow">Catatan</h1>
      <button class="desk-btn ${catatanLoading ? "spin-ico" : ""}" data-act="catatan-muat-ulang"
        ${busy ? "disabled" : ""} aria-busy="${catatanLoading}" aria-live="polite"
        aria-label="${catatanLoading ? "Sedang memuat ulang catatan" : "Muat ulang catatan"}">${ico("refresh")} ${catatanLoading ? "Memuat ulang\u2026" : "Muat ulang"}</button>
      <button class="desk-btn desk-btn-blue" data-act="catatan-baru"
        ${busy || catatanList === null ? "disabled" : ""}>+ Catatan baru</button>
    </div>
    <p class="sub">Tersimpan terenkripsi di perangkat ini. Tidak disinkronkan ke akun atau cloud mana pun.</p>
    <div style="margin-top:16px"><input class="search" type="search" placeholder="Cari catatan…"
      data-keep="catatan-cari" value="${esc(catatanCari)}" aria-label="Cari catatan" /></div>
    <div style="margin-top:16px" class="stack">
    ${form}
    ${catatanError ? `<div class="banner err" role="alert">${esc(catatanError)}
        <button class="btn soft sm ${catatanLoading ? "spin-ico" : ""}" data-act="catatan-muat-ulang" ${busy ? "disabled" : ""} aria-busy="${catatanLoading}">${ico("refresh")} ${catatanLoading ? "Memuat ulang\u2026" : "Muat ulang"}</button></div>` : ""}
    ${catatanList === null
      ? (catatanLoading ? `<p class="sub" role="status">Memuat catatan…</p>`
         : catatanError ? "" : `<p class="sub">Catatan belum terbaca.</p>
           <p><button class="btn soft ${catatanLoading ? "spin-ico" : ""}" data-act="catatan-muat-ulang" ${busy ? "disabled" : ""} aria-busy="${catatanLoading}">${ico("refresh")} Muat catatan</button></p>`)
      : catatanList.length === 0
        ? (catatanForm ? "" : emptyHtml("file", "Belum ada catatan",
            "Buat catatan pertamamu — tersimpan terenkripsi di perangkat ini.",
            `<p style="margin-top:14px"><button class="btn" data-act="catatan-baru">${ico("plus")} Catatan baru</button></p>`))
        : shown.length === 0
          ? emptyHtml("search", "Tidak ada catatan yang cocok", "Coba kata kunci lain.")
          : shown.map((n) => `
            <article class="desk-k desk-col" aria-label="Catatan ${esc(n.judul || "tanpa judul")}">
              <div class="desk-r desk-nowrap">
                <b class="grow ellipsis">${esc(n.judul || "Tanpa judul")}</b>
                ${n.pin ? `<span class="badge">Disematkan</span>` : ""}
                <span class="desk-m">${esc(fmtDate(n.updatedAt))} ${esc(fmtTime(n.updatedAt))}</span>
              </div>
              ${n.isi ? `<p class="note-isi">${esc(n.isi)}</p>` : ""}
              <div class="desk-r">
                <button class="desk-btn" data-act="catatan-pin" data-arg="${esc(n.id)}"
                  aria-pressed="${n.pin}" ${busy ? "disabled" : ""}>${n.pin ? "Lepas sematan" : "Sematkan"}</button>
                <button class="desk-btn" data-act="catatan-edit" data-arg="${esc(n.id)}"
                  ${busy ? "disabled" : ""}>Edit</button>
                <span class="grow"></span>
                <button class="desk-btn" data-act="catatan-hapus" data-arg="${esc(n.id)}"
                  ${busy ? "disabled" : ""}>Hapus</button>
              </div>
            </article>`).join("")}
    </div>`);
}

/* ---------- form profil (tambah / edit) ---------- */
function profilFormHtml(mode: "tambah" | "edit", a?: Account): string {
  const nama = drafts.get("profil-nama") ?? a?.alias ?? "";
  const role = drafts.get("profil-role") ?? a?.role ?? "";
  // Foto profil akun (avatarUrl) tidak dipakai; unggahan user saja.
  const avatarImg = formAnimal ? "" : formAvatar ||
    ((a?.avatarChoice === "unggah" || !a?.avatarChoice)
      ? safeImg(a?.profileAvatarUrl) : "");
  const bgImg = safeBackgroundUrl(formBg) || safeBackgroundUrl(a?.backgroundUrl);
  const animal = formAnimal;
  return page(`
    <div class="dialog-card" role="dialog" aria-label="${mode === "tambah" ? "Tambah akun Muse" : "Edit profil"}">
    <div class="topbar mob-only">${backBtn(mode === "edit" && a ? `detail:${a.uuid}` : "akun")}
      <span class="title">${mode === "tambah" ? "Tambah akun" : "Edit profil"}</span></div>
    <h2 class="desk-only dialog-title">${mode === "tambah" ? "Tambah akun Muse" : "Edit profil"}</h2>
    <div class="form-cols">
    <div class="form-col desk-col">
    <div class="profile-head">
      <div class="bg" ${bgImg ? `style="background-image:url(&quot;${esc(bgImg)}&quot;)"`
        : `style="background:${esc(formBgColor || "#dbe7fb")}"`}></div>
      <div class="body">
        <span class="avatar lg desk-av-lg" style="background:#fff" aria-hidden="true">
          ${avatarImg ? `<img src="${esc(avatarImg)}" alt="" />`
            : animal ? animalSvg(animal, 79) : museAvatarSvg(79)}</span>
        <div class="row" style="justify-content:center">
          <button class="btn soft sm" data-act="pilih-gambar" data-arg="avatar">Ganti avatar</button>
          <button class="btn soft sm" data-act="pilih-gambar" data-arg="latar">Ganti latar</button>
        </div>
      </div>
    </div>
    <div class="field"><label>Avatar</label>
      <p class="sub small">Standar: avatar Muse. Pilih sendiri untuk akun ini bila mau — foto profil akun tidak dipakai.</p>
      <div class="animal-row">
        <button class="animal-btn ${!formAnimal && !avatarImg ? "on" : ""}" data-act="pilih-hewan"
          data-arg="" aria-label="Avatar Muse standar" title="Muse standar"
          aria-pressed="${!formAnimal && !avatarImg}"><span class="desk-av">${museAvatarSvg()}</span>
          <span class="animal-name">Muse</span></button>
        ${AVATAR_ANIMALS.map((n) =>
        `<button class="animal-btn ${formAnimal === n ? "on" : ""}" data-act="pilih-hewan"
          data-arg="${n}" aria-label="Avatar ${n.toLowerCase()}" title="${n.toLowerCase()}"
          aria-pressed="${formAnimal === n}"><span class="desk-av">${animalSvg(n)}</span>
          <span class="animal-name">${n}</span></button>`).join("")}
        <button class="desk-btn" data-act="pilih-gambar" data-arg="avatar">Unggah</button></div>
      <p class="hint">Atau unggah sendiri lewat Ganti avatar di atas.</p></div>
    <div class="field"><label>Latar</label>
      <div class="color-row">${AVATAR_BGS.map(([n, c]) =>
        `<button class="swatch ${formBgColor === c ? "on" : ""}" style="background:${c}"
          data-act="pilih-latar-warna" data-arg="${c}" aria-label="Latar ${n}" title="${n}"
          aria-pressed="${formBgColor === c}"></button>`).join("")}
        <button class="desk-btn" data-act="pilih-gambar" data-arg="latar">Unggah</button></div>
      <p class="hint">Biru muda, krem, sage, lilac, abu — atau unggah sendiri lewat Ganti latar.</p></div>
    <div class="field"><label for="f-nama">Nama akun</label>
      <input id="f-nama" type="text" data-keep="profil-nama" value="${esc(nama)}"
        placeholder="Contoh: Akun Riset" maxlength="60" autocomplete="off" /></div>
    <div class="field"><label for="f-role">Role (bebas)</label>
      <input id="f-role" type="text" data-keep="profil-role" value="${esc(role)}"
        placeholder="Contoh: Penulis naskah" maxlength="60" autocomplete="off" /></div>
    <div class="field"><label>Warna akun</label>
      <div class="color-row">${AVATAR_COLORS.map((c) =>
        `<button class="swatch ${formColor === c ? "on" : ""}" style="background:${c}"
          data-act="pilih-warna" data-arg="${c}" aria-label="Warna avatar ${c}"
          aria-pressed="${formColor === c}"></button>`).join("")}</div></div>
    </div>
    <div class="form-col desk-col">
    ${mode === "tambah" ? `<div class="desk-k desk-col proxy-card">
      <b class="row" style="gap:8px">${ico("lock")} Sesi terpisah</b>
      <p class="sub small">Setiap akun punya sesi login sendiri yang
      tersimpan terenkripsi di perangkat ini. Akun lain tidak bisa melihat sesinya.
      Login membuka jendela Muse resmi untuk akun ini.</p>
      <p class="sub small"><b>Akun baru?</b> Buat dulu akun Muse-nya
      di browser biasa (Chrome/Edge) sampai selesai, baru login di
      sini. Meta menolak membuat akun baru di dalam jendela login
      aplikasi (&ldquo;You can&rsquo;t create a new account right
      now&rdquo;) — itu penolakan Meta, bukan error Muse Hub, dan
      tidak bisa diakali dari sini.</p></div>` : `
    <div class="desk-k desk-col proxy-card">
      <b class="row" style="gap:8px">${ico("lock")} Sesi terpisah</b>
      <p class="sub small">Perubahan profil hanya mengubah tampilan lokal akun ini.</p></div>`}
    <span class="grow"></span>
    <div class="dialog-actions">
      <button class="btn ghost" data-act="nav"
        data-arg="${mode === "edit" && a ? `detail:${a.uuid}` : "akun"}">Batal</button>
      <button class="btn" data-act="${mode === "tambah" ? "simpan-tambah" : "simpan-edit"}"
        data-arg="${esc(a?.uuid ?? "")}" ${isBusy() ? "disabled" : ""}>
        ${busyText() ? esc(busyText()) : mode === "tambah" ? "Login Muse" : "Simpan perubahan"}</button>
    </div>
    </div></div></div>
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
    <div class="detail-akun">
    <div class="profile-head">
      <div class="bg" ${bg ? `style="background-image:url(&quot;${esc(bg)}&quot;)"` : ""}></div>
      <div class="body">${avatarHtml(a, "lg")}
        <div style="font-size:22px;font-weight:750">${esc(a.alias)}</div>
        <p class="sub">${esc([a.role, a.accountEmail].filter(Boolean).join(" · ") || "Akun Muse")}</p>
        <p style="margin:10px 0 2px"><span class="dot ${st.cls}" style="display:inline-block"></span>
          <span class="status-txt"> ${esc(st.label)}</span></p>
      </div>
    </div>
    ${loginErrorHtml(uuid)}
    ${err ? `<div class="banner err" role="alert">Login bermasalah. ${esc(err)}</div>` : ""}
    ${a.authState !== "authenticated" ? `<div class="banner warn" role="note">
      <span class="grow"><b>Belum punya akun Muse?</b> Buat dulu
      akunnya di browser biasa (Chrome/Edge) sampai selesai, baru
      ketuk Login lagi di sini. Meta menolak membuat akun baru di
      dalam jendela login aplikasi (&ldquo;You can&rsquo;t create a
      new account right now&rdquo;) — itu penolakan Meta, bukan
      error Muse Hub, dan tidak bisa diakali dari sini.</span></div>` : ""}
    ${quotaWarn(a) ? `<div class="banner warn" role="alert">${ico("alert")} Kuota akun ini hampir habis.</div>` : ""}
    <section class="card" aria-label="Sisa kuota"><b>Sisa kuota</b>
      <p class="sub" style="margin-top:4px">${esc(quotaLabel(a))}</p>
      <p class="sub small">${esc(quotaSyncedLabel(a.quotaSyncedAtMs))}</p>
      ${d ? quotaRow(cleanLabel(d.planLabel), cleanLabel(d.planValue), cleanLabel(d.planSubtext), d.planUsedPercent)
           + quotaRow(cleanLabel(d.extraLabel), cleanLabel(d.extraValue), cleanLabel(d.extraSubtext), d.extraUsedPercent) : ""}
    </section>
    <div class="stack" style="margin-top:16px">
      <button class="btn block" data-act="chat-akun" data-arg="${esc(uuid)}">${ico("message")} Buka chat pribadi</button>
      <button class="btn ${a.authState === "authenticated" ? "soft" : ""} block" data-act="login-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""} aria-busy="${isBusy(`akun:${uuid}`)}">
        ${busyText(`akun:${uuid}`) ? esc(busyText(`akun:${uuid}`))
          : a.authState === "authenticated" ? "Buka Muse" : "Login lagi"}</button>
      <button class="btn ghost block" data-act="edit-akun" data-arg="${esc(uuid)}">${ico("pencil")} Edit profil</button>
      <button class="btn ghost block" data-act="logout-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>Keluar</button>
      <button class="btn danger block" data-act="hapus-akun" data-arg="${esc(uuid)}" ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>Hapus akun</button>
    </div></div>`);
}

/* ---------- chat (pribadi & grup) ---------- */
// Bubble custom Muse Hub (bukan WhatsApp): kaca pastel, radius
// asimetris, tanpa ekor, avatar Muse/pilihan user di samping.
// Isi kosong saat bekerja = indikator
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
// 0.9.42 scroll mulus: markdown pesan selesai di-cache (id+hash
// isi), render/stream tidak mem-parse ulang seluruh riwayat.
const mdCache = new Map<string, string>();
function mdCached(m: Msg, text: string): string {
  if (!TERMINAL_STATUSES.has(m.status)) return renderMarkdown(text);
  let h = 0; for (let i = 0; i < text.length; i++)
    h = (h * 31 + text.charCodeAt(i)) >>> 0;
  const key = `${m.id}:${text.length}:${h}`;
  const hit = mdCache.get(key);
  if (hit != null) return hit;
  const html = renderMarkdown(text);
  if (mdCache.size > 400) mdCache.clear();
  mdCache.set(key, html);
  return html;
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
  const av = !me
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
    : `<span class="msg-text md">${mdCached(m, parsed.text)}</span>`;
  const bubble = `<div class="bubble">${senderHtml}${att}` +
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
      ? `<button class="btn sm" data-act="login-akun" data-arg="${esc(loginUuid)}" aria-busy="${isBusy(`akun:${loginUuid}`)}"
           ${isBusy(`akun:${loginUuid}`) ? "disabled" : ""}>Login lagi</button>${retryBtn}`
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
      `<div class="bubble">${group && sender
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
/* Mikrofon chat: Web Speech API bila WebView menyediakannya. */
interface MicRec { lang: string; interimResults: boolean; continuous: boolean;
  start(): void; stop(): void;
  onresult: ((e: { resultIndex: number; results: ArrayLike<
    { isFinal: boolean; 0: { transcript: string } }> }) => void) | null;
  onerror: ((e: { error: string }) => void) | null;
  onend: (() => void) | null }
const micCtor = (): (new () => MicRec) | null => {
  const w = window as unknown as Record<string, unknown>;
  const ctor = w.SpeechRecognition ?? w.webkitSpeechRecognition;
  return typeof ctor === "function" ? ctor as new () => MicRec : null;
};
let micRec: MicRec | null = null; let micChatKey = ""; let micStopping = false;
// Status dikte terakhir per chat, tampil di composer (bukan hanya
// toast sesaat): berhenti/gagal/izin ditolak jujur apa adanya.
let micNote: { chatKey: string; text: string } | null = null;
function stopMic(note?: string): void {
  if (!micRec) return;
  micStopping = true;
  if (note) micNote = { chatKey: micChatKey, text: note };
  try { micRec.stop(); } catch { /* sudah berhenti */ }
  micRec = null; micChatKey = "";
}
function toggleMic(chatKey: string): void {
  if (micRec && micChatKey === chatKey) {
    stopMic("Dikte berhenti."); render(); return;
  }
  stopMic();
  const Ctor = micCtor();
  if (!Ctor) {
    micNote = { chatKey,
      text: "Mikrofon tidak tersedia di perangkat ini." };
    toast(micNote.text); render(); return;
  }
  const rec = new Ctor();
  rec.lang = "id-ID"; rec.interimResults = false; rec.continuous = false;
  micRec = rec; micChatKey = chatKey; micStopping = false;
  micNote = null;
  let gotText = false; let errored = false;
  rec.onresult = (e) => {
    let text = "";
    for (let i = e.resultIndex; i < e.results.length; i++)
      if (e.results[i].isFinal) text += e.results[i][0].transcript;
    if (!text.trim()) return;
    gotText = true;
    const key = `chat:${chatKey}`;
    // Append ke draft terkini (termasuk yang diketik selagi
    // mendengarkan), tidak pernah menimpanya.
    const ta = app.querySelector<HTMLTextAreaElement>(
      `[data-keep="${CSS.escape(key)}"]`);
    const next = appendTranscript(ta?.value ?? drafts.get(key) ?? "", text);
    drafts.set(key, next);
    draftGen.set(chatKey, (draftGen.get(chatKey) ?? 0) + 1);
    // Samakan DOM agar render() tidak menimpa draft hasil dikte.
    if (ta) ta.value = next;
    persistDrafts(); render();
  };
  rec.onerror = (e) => {
    errored = true;
    const msg = micStopping ? null : speechErrorLabel(e.error);
    if (micRec === rec) { micRec = null; micChatKey = ""; }
    if (msg) { micNote = { chatKey, text: msg }; toast(msg); }
    render();
  };
  rec.onend = () => {
    if (micRec === rec) { micRec = null; micChatKey = ""; }
    if (!errored && !micStopping)
      micNote = { chatKey, text: gotText
        ? "Dikte selesai — hasil masuk ke kolom tulis, belum terkirim."
        : "Dikte berhenti tanpa hasil. Ketuk mikrofon untuk mencoba lagi." };
    render();
  };
  try { rec.start(); render(); }
  catch { micRec = null; micChatKey = "";
    micNote = { chatKey,
      text: "Mikrofon tidak bisa dimulai. Periksa izin mikrofon lalu coba lagi." };
    toast(micNote.text);
    render(); }
}

function composerHtml(chatKey: string, placeholder: string, sendAct: string, sendArg: string,
                      disabled = false): string {
  const atts = attachMap.get(chatKey) ?? [];
  const queuedCount = sendQueue.get(chatKey)?.length ?? 0;
  const sending = isBusy(chatKey);
  const listening = micRec != null && micChatKey === chatKey;
  const micBtn = micCtor()
    ? `<button class="icon-btn ${listening ? "mic-on" : ""}" data-act="mic"
        data-arg="${esc(chatKey)}" aria-pressed="${listening}"
        aria-label="${listening ? "Berhenti mendengarkan" : "Mikrofon — dikte suara"}"
        title="${listening ? "Berhenti mendengarkan" : "Dikte suara"}"
        ${disabled ? "disabled" : ""}>${ico("mic")}</button>`
    : `<button class="icon-btn" disabled aria-disabled="true"
        aria-label="Mikrofon tidak tersedia di perangkat ini"
        title="Mikrofon tidak tersedia di perangkat ini">${ico("mic")}</button>`;
  return `<div class="composer">
    ${mentionOpenFor === chatKey ? mentionHtml(chatKey) : ""}
    ${queuedCount ? `<p class="queue-note" role="status">${queuedCount} pesan antre — terkirim berurutan setelah pesan sebelumnya. ${queuePersistOk
      ? "Antrean teks tersimpan di perangkat ini."
      : "Penyimpanan HP penuh: antrean hanya ada di sesi ini dan hilang bila aplikasi ditutup."}</p>` : ""}
    ${unknownSend.has(chatKey) ? `<p class="queue-note" role="status">Status kirim pesan sebelumnya belum diketahui — antrean ditahan sampai tersinkron.</p>` : ""}
    ${listening ? `<p class="queue-note" role="status">Mendengarkan… bicara sekarang, ketuk mikrofon lagi untuk berhenti. Hasil dikte ditambahkan ke kolom tulis, tidak menimpa draft.</p>`
      : micNote?.chatKey === chatKey
        ? `<p class="queue-note" role="status">${esc(micNote.text)}</p>` : ""}
    ${atts.length ? `<div class="attach-chips">${atts.map((f, i) =>
      `<span class="attach-chip">${thumbHtml(f)} <span class="ellipsis">${esc(f.name)}</span> ${fmtSize(f.size)}
        <button data-act="hapus-lampiran" data-arg="${esc(chatKey)}" data-idx="${i}"
          aria-label="Hapus lampiran ${esc(f.name)}">${ico("x")}</button></span>`).join("")}</div>` : ""}
    <div class="box">
      <button class="icon-btn attach-btn" data-act="buka-lampirkan" data-arg="${esc(chatKey)}"
        aria-label="Lampirkan" ${disabled ? "disabled" : ""}>${ico("paperclip")}<span class="desk-only">Lampirkan</span></button>
      ${micBtn}
      <textarea data-keep="chat:${esc(chatKey)}" rows="1" placeholder="${esc(placeholder)}"
        aria-label="Tulis pesan" ${disabled ? "disabled" : ""}>${esc(drafts.get(`chat:${chatKey}`) ?? "")}</textarea>
      <button class="send-btn" data-act="${sendAct}" data-arg="${esc(sendArg)}"
        aria-label="${sending ? "Antrekan pesan" : "Kirim pesan"}"
        ${disabled ? "disabled" : ""}><span class="desk-only">Kirim</span><span class="mob-only">${ico("send")}</span></button>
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
    !!a && groupMemberEligible(a.authState, !!accountError(a.uuid)));
const memberNames = (g: GroupChat): string[] =>
  g.members.map((m) => accountBy(m.uuid)).filter(Boolean)
    .flatMap((a) => [a!.alias, label(a!)]);

const pesanBaruHtml = (): string => chatNewBelow
  ? `<button class="pesan-baru" data-act="pesan-baru" aria-label="Pesan baru, turun ke bawah">Pesan baru \u2193</button>` : "";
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
  const todayMsgs = msgs.filter((m) => (m.createdAtMs ?? 0) >= today0.getTime() && m.role !== "user").slice(-4);
  return `<main class="chat-page"><div class="chat-layout">
    <div class="desk-chat-col desk-only">
      <div class="desk-btn on" aria-current="page">Chat utama</div>
    </div>
    <div class="chat-col">
    <div class="chat-head">${backBtn(`detail:${uuid}`)}${avatarHtml(a, "sm")}
      <div class="grow"><b class="ellipsis" style="display:block">${esc(a.alias)}</b>
      <span class="muted small">${esc([a.role, st.label].filter(Boolean).join(" \u00b7 "))}</span></div>
</div>
    ${online ? "" : `<div style="padding:0 16px">${offlineBanner()}</div>`}
    ${noticeHtml() ? `<div style="padding:10px 12px 0">${noticeHtml()}</div>` : ""}
    ${loginErrorHtml(uuid) ? `<div style="padding:10px 12px 0">${loginErrorHtml(uuid)}</div>` : ""}
    ${a.authState !== "authenticated" ? `<div style="padding:10px 12px 0">
      <div class="banner warn" style="margin:0" role="alert"><span class="grow">Akun ini belum login. Login lagi untuk melanjutkan chat.</span>
      <button class="btn sm" data-act="login-akun" data-arg="${esc(uuid)}" aria-busy="${isBusy(`akun:${uuid}`)}"
        ${isBusy(`akun:${uuid}`) ? "disabled" : ""}>${busyText(`akun:${uuid}`) ? esc(busyText(`akun:${uuid}`)) : "Login lagi"}</button></div></div>` : ""}
    ${roundBarHtml(msgs, "stop-direct", stopMsg?.id ?? "", chatKey)}
    <div class="chat-scroll" id="chat-scroll">
      ${msgs.length ? msgsHtml(msgs, { group: false, retryAct: "retry-direct",
          retryArg: uuid, chatKey, loginUuid: uuid })
        : emptyHtml("message", "Belum ada pesan", `Mulai obrolan dengan ${a.alias}.`)}
    </div>
    ${pesanBaruHtml()}
    ${composerHtml(chatKey, "Tulis pesan...", "kirim-direct", uuid)}
    </div><aside class="chat-side desk-profile" aria-label="Panel akun">
      ${deskAvatarHtml(a, "desk-av-lg")}
      <h2>${esc(a.alias)}</h2>
      <span class="desk-m"><span class="dot ${st.cls} desk-dot" aria-hidden="true"></span> ${esc([st.label, a.role].filter(Boolean).join(" · "))}</span>
      <div class="desk-r desk-icon-row">
        <button class="desk-btn" data-act="nav" data-arg="keamanan" aria-label="Keamanan" title="Keamanan">${refIco("keamanan", 18)}</button>
        <button class="desk-btn" data-act="detail-akun" data-arg="${esc(uuid)}" aria-label="Identitas" title="Identitas">${refIco("pengaturan", 18)}</button>
      </div>
      <h3 class="desk-self-start">Hari ini</h3>
      ${todayMsgs.length ? todayMsgs.map((m) => `<div class="desk-r desk-nowrap recent-row desk-self-stretch">
          <span class="desk-av desk-av-sm" aria-hidden="true">${refIco(WORKING.has(m.status) ? "jam" : "cek", 18)}</span>
          <div class="grow"><b class="ellipsis desk-block">${esc(stripMarkdown(cleanContent(m.content ?? "").split("\n")[0]) || workingLabel(m.status, m.stageLabel))}</b>
          <div class="desk-m">${esc(WORKING.has(m.status) ? "Sedang dikerjakan" : "Selesai")}<br />${esc(fmtTime(m.createdAtMs))}</div></div></div>`).join("")
        : `<p class="desk-m desk-self-start">Belum ada aktivitas hari ini. ${todayN} pesan hari ini.</p>`}
      <p class="desk-m desk-self-start">Identitas: ${esc(a.accountEmail ?? "belum diketahui")} · ${msgs.length} pesan tersimpan. Sesi terpisah, terenkripsi di perangkat ini.</p>
      <span class="grow"></span>
      <div class="desk-r">
        <button class="desk-btn" data-act="edit-akun" data-arg="${esc(uuid)}">Edit</button>
        <button class="desk-btn" data-act="logout-akun" data-arg="${esc(uuid)}">Logout</button>
        <button class="desk-btn" data-act="hapus-akun" data-arg="${esc(uuid)}">Hapus</button>
      </div>
    </aside></div>
  </main>`;
}

const GRUP_MODES = [
  { id: "parallel", short: "Paralel", label: "Paralel", desc: GROUP_MODE_DESC.parallel },
  { id: "review", short: "Review", label: "Review", desc: GROUP_MODE_DESC.review },
  { id: "a2a_relay", short: "Estafet", label: "Estafet", desc: GROUP_MODE_DESC.a2a_relay },
  { id: "commander", short: "Komandan", label: "Komandan", desc: GROUP_MODE_DESC.commander },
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
  const rondeN = g.messages.filter((m) => m.role === "user").length;
  return `<main class="chat-page"><div class="chat-layout">
    <div class="desk-chat-col desk-only grup-panel">
      <h3>Anggota</h3>
      ${members.map((a) => `<button class="desk-btn desk-r desk-nowrap ${target === a.uuid ? "on" : ""}"
        data-act="mention-chip" data-arg="${esc(id)}" data-uuid="${esc(a.uuid)}"
        aria-pressed="${target === a.uuid}">${deskAvatarHtml(a, "desk-av-xs")}@${esc(a.alias)}</button>`).join("")}
      <button class="desk-btn" data-act="buka-tambah-anggota" data-arg="${esc(id)}">+ Tambah anggota</button>
      <button class="desk-btn ${target === ALL_TARGET ? "on" : ""}" data-act="mention-chip"
        data-arg="${esc(id)}" data-uuid="${ALL_TARGET}" aria-pressed="${target === ALL_TARGET}">@Semua</button>
      <button class="desk-btn ${target === AUTO_TARGET ? "on" : ""}" data-act="mention-chip"
        data-arg="${esc(id)}" data-uuid="${AUTO_TARGET}" aria-pressed="${target === AUTO_TARGET}">@Otomatis</button>
      <p class="desk-m">${esc(modeHint(g.workflowMode, target, eligibleMembers(g).length))}</p>
    </div>
    <div class="chat-col">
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
        ${pesanBaruHtml()}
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
        ${composerHtml(chatKey, "Tulis pesan, pakai @", "kirim-grup", id)}`}
    </div>
    <aside class="chat-side desk-profile desk-mode-panel grup-panel" aria-label="Mode grup">
      <h3 class="desk-self-start">Mode grup</h3>
      ${GRUP_MODES.map((m) => `<button class="desk-btn mode-btn ${g.workflowMode === m.id ? "on" : ""}"
        data-act="grup-mode-chat" data-arg="${esc(id)}" data-mode="${m.id}"
        aria-pressed="${g.workflowMode === m.id}" ${modeBusy ? "disabled" : ""}>
        <b>${m.short}</b><span class="mode-desc">${esc(m.desc)}</span></button>`).join("")}
      <button class="desk-btn desk-btn-blue" data-act="stop-grup" data-arg="${esc(id)}"
        ${working ? "" : "disabled"}>Stop</button>
      <h3 class="desk-self-start">Hari ini</h3>
      ${rondeN ? Array.from({ length: Math.min(rondeN, 4) }, (_, i) => {
        const n = rondeN - i;
        const last = i === 0;
        return `<div class="desk-r desk-nowrap recent-row desk-self-stretch">
          <span class="desk-av desk-av-sm" aria-hidden="true">${refIco(last && working ? "jam" : "cek", 18)}</span>
          <div><b>Ronde ${n}</b><div class="desk-m">${last && working ? "Sedang berjalan" : "Selesai"}</div></div></div>`;
      }).join("") : `<p class="desk-m desk-self-start">Belum ada ronde hari ini.</p>`}
    </aside></div>
  </main>`;
}

/* ---------- Grup / Buat grup ---------- */
function grupHtml(): string {
  const list = groups();
  return page(`
    <div class="desk-chat-layout desk-only">
      <div class="desk-chat-col grup-panel">
        <h3>Anggota</h3>
        <p class="desk-m">${list.length ? "Pilih grup di daftar samping." : "Belum ada grup."}</p>
        <button class="desk-btn" data-act="nav" data-arg="buatGrup">+ Tambah anggota</button>
      </div>
      <div class="desk-chat-center">
        <div class="desk-chat-empty">
          <b>${list.length ? "Pilih grup di samping" : "Belum ada grup"}</b>
          <p class="desk-m">Obrolan beberapa akun Muse sekaligus.</p>
          <button class="desk-btn desk-btn-blue" data-act="nav" data-arg="buatGrup">+ Buat grup</button>
        </div>
      </div>
      <div class="desk-profile desk-mode-panel grup-panel">
        <h3 class="desk-self-start">Mode grup</h3>
        ${GRUP_MODES.map((m) => `<p class="mode-desc-block"><b>${m.label}</b><span>${esc(m.desc)}</span></p>`).join("")}
        <h3 class="desk-self-start">Hari ini</h3>
        <p class="desk-m desk-self-start">Belum ada ronde hari ini.</p>
      </div>
    </div>
    <div class="mob-only">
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
    <p style="margin-top:16px"><button class="btn block" data-act="nav" data-arg="buatGrup">${ico("plus")} Buat grup</button></p></div>`,
    "grup");
}
function buatGrupHtml(): string {
  if (accounts().length === 0) return page(`
    <div class="dialog-card dialog-sm" role="dialog" aria-label="Buat grup">
    <div class="topbar mob-only">${backBtn("grup")}<span class="title">Buat grup</span></div>
    <h2 class="desk-only dialog-title">Buat grup</h2>
    <div class="field"><label>Anggota</label>
      <div class="member-tiles">
        <button class="member-tile" data-act="nav" data-arg="tambahAkun">
          <span class="member-plus" aria-hidden="true">+</span><b>Tambah</b>
          <span class="desk-m">Tambah akun dulu</span></button>
      </div>
      <p class="hint">Grup butuh anggota. Tambahkan akun Muse dulu.</p></div>
    <div class="dialog-actions">
      <button class="btn ghost" data-act="nav" data-arg="grup">Batal</button>
      <button class="btn" data-act="nav" data-arg="tambahAkun">Tambah akun</button>
    </div></div>`);
  return page(`
    <div class="dialog-card dialog-sm" role="dialog" aria-label="Buat grup">
    <div class="topbar mob-only">${backBtn("grup")}<span class="title">Buat grup</span></div>
    <h2 class="desk-only dialog-title">Buat grup</h2>
    <div class="field"><label for="g-nama">Nama grup</label>
      <input id="g-nama" type="text" data-keep="grup-nama" value="${esc(drafts.get("grup-nama") ?? "")}"
        placeholder="Contoh: Tim Konten" maxlength="32" autocomplete="off" /></div>
    <div class="field"><label>Anggota (${grupSelected.size} dipilih)</label>
      <div class="member-tiles">${accounts().map((a) => {
        const on = grupSelected.has(a.uuid);
        return `<button class="member-tile ${on ? "on" : ""}" data-act="grup-anggota" data-arg="${esc(a.uuid)}"
          aria-pressed="${on}">${deskAvatarHtml(a, "desk-av-md")}
          <b class="ellipsis">${esc(a.alias)}</b>
          <span class="tick ${on ? "on" : ""}" aria-hidden="true">${on ? ico("check") : ""}</span></button>`;
      }).join("")}
        <button class="member-tile" data-act="nav" data-arg="tambahAkun">
          <span class="member-plus" aria-hidden="true">+</span><b>Tambah</b>
          <span class="desk-m">Akun baru</span></button>
      </div></div>
    <div class="field"><label>Mode</label>
      <div class="mode-grid">${GRUP_MODES.map((m) =>
        `<button class="desk-btn mode-btn ${grupMode === m.id ? "on" : ""}" data-act="grup-mode"
          data-arg="${m.id}" aria-pressed="${grupMode === m.id}">
          <b>${m.short}</b><span class="mode-desc">${esc(m.desc)}</span></button>`).join("")}</div></div>
    <div class="dialog-actions">
      <button class="btn ghost" data-act="nav" data-arg="grup">Batal</button>
      <button class="btn" data-act="simpan-grup" ${isBusy() ? "disabled" : ""}>
        ${busyText() ? esc(busyText()) : "Buat grup"}</button>
    </div></div>`);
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
    act: string; arg: string; badge: string }
  const items: Item[] = [];
  for (const g of groups()) {
    for (const t of g.taskCards ?? []) {
      const st = TASK_STATUS[t.status] ?? TASK_STATUS.todo;
      items.push({ cls: activityClass(t.status), title: t.title,
        sub: [g.name, t.currentOwnerName ? cleanSystemLabel(t.currentOwnerName, "Anggota grup") : ""]
          .filter(Boolean).join(" · "), at: t.updatedAtMs ?? 0,
        act: "chat-grup", arg: g.id, badge: st.label });
    }
    for (const m of g.messages) {
      if (m.status === "waiting_approval")
        items.push({ cls: "persetujuan", title: "Menunggu persetujuanmu",
          sub: g.name, at: m.createdAtMs ?? 0, act: "chat-grup", arg: g.id,
          badge: "menunggu persetujuan" });
      else if (WORKING.has(m.status))
        items.push({ cls: "aktif", title: workingLabel(m.status, m.stageLabel),
          sub: g.name, at: m.createdAtMs ?? 0, act: "chat-grup", arg: g.id,
          badge: "aktif" });
      else if (m.role !== "user" && m.status === "done" && cleanContent(m.content ?? ""))
        items.push({ cls: "selesai",
          title: cleanContent(m.content).split("\n")[0].slice(0, 80),
          sub: g.name, at: m.createdAtMs ?? 0, act: "chat-grup", arg: g.id,
          badge: "selesai" });
    }
  }
  for (const a of accounts()) for (const m of directMsgs(a.uuid)) {
    if (m.status === "waiting_approval")
      items.push({ cls: "persetujuan", title: "Menunggu persetujuanmu",
        sub: a.alias, at: m.createdAtMs ?? 0, act: "chat-akun", arg: a.uuid,
        badge: "menunggu persetujuan" });
    else if (WORKING.has(m.status))
      items.push({ cls: "aktif", title: workingLabel(m.status, m.stageLabel),
        sub: a.alias, at: m.createdAtMs ?? 0, act: "chat-akun", arg: a.uuid,
        badge: "aktif" });
    else if (m.role !== "user" && m.status === "done" && cleanContent(m.content ?? ""))
      items.push({ cls: "selesai",
        title: cleanContent(m.content).split("\n")[0].slice(0, 80),
        sub: a.alias, at: m.createdAtMs ?? 0, act: "chat-akun", arg: a.uuid,
        badge: "selesai" });
  }
  items.sort((x, y) => y.at - x.at);
  const aktifN = items.filter((i) => i.cls !== "selesai").length;
  const selesaiN = items.filter((i) => i.cls === "selesai").length;
  const list = items.filter((i) => tugasTab === "semua" ||
    (tugasTab === "aktif" ? i.cls !== "selesai" : i.cls === "selesai")).slice(0, 30);
  const tab = (id: typeof tugasTab, label: string, n: number) =>
    `<button class="desk-btn ${tugasTab === id ? "on" : ""}" data-act="tugas-tab" data-arg="${id}"
      aria-pressed="${tugasTab === id}">${label} (${n})</button>`;
  return page(`
    <h1 class="mob-only">Aktivitas</h1>
    <p class="sub mob-only">Tugas dan permintaan dari semua akun dan grup.</p>
    <div class="desk-r desk-page-col">
      ${tab("semua", "Semua", items.length)}${tab("aktif", "Aktif", aktifN)}${tab("selesai", "Selesai", selesaiN)}
    </div>
    <div class="desk-col" style="margin-top:12px">
    ${list.length === 0
      ? `<div class="desk-k"><div class="desk-r desk-nowrap recent-row">
          <span class="desk-av desk-av-sm" aria-hidden="true">${refIco("aktivitas", 18)}</span>
          <div><b>Tidak ada di sini</b>
          <div class="desk-m">${tugasTab === "selesai"
            ? "Tugas yang selesai akan muncul di sini."
            : "Tidak ada tugas aktif saat ini."}</div></div></div></div>`
      : list.map((i) => `<button class="desk-k activity-row" data-act="${i.act}" data-arg="${esc(i.arg)}">
          <span class="desk-r desk-nowrap recent-row">
            <span class="desk-av desk-av-sm" aria-hidden="true">${refIco(i.cls === "selesai" ? "cek" : "jam", 18)}</span>
            <span class="grow"><b class="ellipsis desk-block">${esc(i.title)}</b>
            <span class="desk-m desk-block">${esc(i.sub)} · ${esc(i.badge)}<br />${esc(fmtTime(i.at))}</span></span>
          </span></button>`).join("")}
    </div>`, "tugas");
}

/* ---------- Broadcast ---------- */
function broadcastHtml(): string {
  const list = accounts().filter((a) => a.authState === "authenticated");
  const run = broadcastRun;
  const col = (uuid: string): string => {
    const a = accountBy(uuid); if (!a || !run) return "";
    // Hanya pesan sesudah baseline saat kirim: balasan lama tidak
    // boleh tampil sebagai jawaban broadcast ini.
    const all = directMsgs(uuid);
    const baseAt = all.findIndex((m) => m.id === run.base[uuid]);
    const msgs = baseAt >= 0 ? all.slice(baseAt + 1)
      : all.filter((m) => (m.createdAtMs ?? 0) >= run.at);
    // Balasan pertama sesudah baseline = jawaban broadcast; pesan
    // direct berikutnya (mis. skill) tidak boleh menimpanya.
    const reply = msgs.find((m) => m.role !== "user");
    const status = !reply ? "Menunggu jawaban"
      : reply.status === "waiting_approval" ? "Menunggu persetujuan"
      : WORKING.has(reply.status) ? "Sedang mengetik"
      : reply.status === "error" || reply.status === "needs_auth" ? "Gagal" : "Selesai";
    const body = !reply ? `<p class="desk-m">Menunggu jawaban…</p>`
      : WORKING.has(reply.status) && !cleanContent(reply.content ?? "")
        ? `<p class="work-label" role="status">••• ${esc(workingLabel(reply.status, reply.stageLabel))}</p>`
      : reply.status === "error" || reply.status === "needs_auth"
        ? `<p class="small" style="color:var(--danger)">${esc(errorText(chatErrorCode(reply.error ?? "", false)))}</p>`
      : `<div class="msg-text md">${renderMarkdown(parseMuseOptions(cleanContent(reply.content ?? "")).text)}</div>`;
    return `<section class="desk-k desk-col broadcast-col">
      <h3>${esc(a.alias)}</h3><p class="desk-m">${esc(status)}</p>
      <div class="grow">${body}</div>
      <button class="desk-btn" data-act="chat-akun" data-arg="${esc(uuid)}">Buka chat</button></section>`;
  };
  const selectedN = [...broadcastSelected]
    .filter((u) => list.some((a) => a.uuid === u)).length;
  return page(`
    ${pesanBaruHtml()}
    <h1 class="mob-only">Broadcast</h1>
    <p class="sub mob-only">Satu prompt ke beberapa akun, jawaban berdampingan.</p>
    <div class="desk-col">
      <div class="desk-r" role="group" aria-label="Pilih akun">
        ${list.length ? list.map((a) => {
          const on = broadcastSelected.has(a.uuid);
          return `<button class="desk-btn ${on ? "on" : ""}" data-act="broadcast-akun"
            data-arg="${esc(a.uuid)}" aria-pressed="${on}">${on ? "✓ " : ""}${esc(a.alias)}</button>`;
        }).join("") : `<span class="desk-m">Belum ada akun terhubung — login minimal satu akun cadangan untuk broadcast.</span>
          <button class="desk-btn" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button>`}
      </div>
      <div class="desk-r desk-nowrap">
        <input class="desk-search grow" type="text" data-keep="broadcast-prompt"
          placeholder="Tulis satu prompt untuk semua akun terpilih" aria-label="Prompt"
          value="${esc(drafts.get("broadcast-prompt") ?? "")}" />
        <button class="desk-btn desk-btn-blue" data-act="kirim-broadcast"
          ${isBusy("broadcast") || !list.length ? "disabled" : ""}>
          ${isBusy("broadcast") ? esc(busyText("broadcast")) : `Kirim ke ${selectedN} akun`}</button>
      </div>
      ${run ? `<p class="desk-m">Prompt: ${esc(run.prompt)}</p>
        <div class="broadcast-grid">${run.uuids.map(col).join("")}</div>`
      : `<div class="broadcast-grid">
          <section class="desk-k desk-col broadcast-col"><h3>Jawaban akun</h3>
            <p class="desk-m">Belum ada broadcast terkirim.</p>
            <p>Jawaban tiap akun akan tampil berdampingan di sini.</p></section>
          <section class="desk-k desk-col broadcast-col"><h3>Jawaban akun</h3>
            <p class="desk-m">Menunggu prompt</p><p>•••</p></section>
        </div>`}
    </div>`, "grup");
}

/* ---------- Skill ---------- */
function skillHtml(): string {
  const list = accounts().filter((a) => a.authState === "authenticated");
  const target = list.find((a) => a.uuid === skillAccount) ?? list[0];
  const q = skillCari.trim().toLowerCase();
  const stars = (n: number): string => "★ " + n.toLocaleString("id-ID");
  const katalog = SKILL_CATALOG.filter((k) =>
    (skillKategori === "Semua" || k.kategori === skillKategori) &&
    (!q || `${k.name} ${k.repo} ${k.kegunaan} ${k.kategori}`.toLowerCase().includes(q)));
  // Indeks asli dipertahankan: hapus pada hasil filter tidak mengenai record lain.
  const records = skillRecords().map((r, i) => ({ r, i })).filter(({ r }) =>
    !q || r.repo.toLowerCase().includes(q) || r.skill.toLowerCase().includes(q));
  const akunBtns = list.length ? list.map((a) =>
      `<button class="desk-btn skcat-btn ${target?.uuid === a.uuid ? "on" : ""}" data-act="skill-akun"
        data-arg="${esc(a.uuid)}" aria-pressed="${target?.uuid === a.uuid}">${esc(a.alias)}</button>`).join("")
    : `<span class="desk-m">belum ada akun terhubung</span>
       <button class="desk-btn skcat-btn" data-act="nav" data-arg="tambahAkun">+ Tambah akun</button>`;
  const katalogHtml = `
      <div class="skcat-chips">${["Semua", ...SKILL_CATEGORIES].map((k) =>
        `<button class="desk-btn skcat-btn ${skillKategori === k ? "on" : ""}" data-act="skill-kategori"
          data-arg="${esc(k)}" aria-pressed="${skillKategori === k}">${esc(k)}</button>`).join("")}</div>
      <p class="desk-m skcat-note">${katalog.length} dari ${SKILL_CATALOG.length} skill terkenal ·
        bintang GitHub per ${esc(SKILL_CATALOG_DATE)} · skill buatan orang lain, baca repo sebelum install.
        Install mengirim ke akun tujuan: “[link repo] tolong install ini dan pakai sebagai skill saya”.</p>
      <div class="skcat-grid">${katalog.map((k) => `
        <section class="desk-k skcat-card">
          <div class="skcat-head"><b class="ellipsis">${esc(k.name)}</b>
            <span class="skcat-stars">${stars(k.stars)}</span></div>
          <div class="desk-m ellipsis">${esc(k.repo)} · ${esc(k.kategori)}</div>
          <p class="skcat-guna">${esc(k.kegunaan)}</p>
          <button class="desk-btn desk-btn-blue skcat-btn" data-act="pasang-skill" data-arg="${esc(k.url)}"
            ${isBusy("skill") || !list.length ? "disabled" : ""}>Install</button>
        </section>`).join("") || `<p class="desk-m">Tidak ada skill cocok dengan pencarian/filter.</p>`}</div>
      <div class="skcat-manual">
        <input class="desk-search" type="text" data-keep="skill-repo" autocomplete="off"
          placeholder="Link repo GitHub lain: https://github.com/pemilik/repo" aria-label="Link repo GitHub"
          value="${esc(drafts.get("skill-repo") ?? "")}" />
        <input class="desk-search" type="text" data-keep="skill-nama" autocomplete="off"
          placeholder="Nama skill" aria-label="Nama skill"
          value="${esc(drafts.get("skill-nama") ?? "")}" />
        <button class="desk-btn skcat-btn" data-act="pasang-skill" data-arg=""
          ${isBusy("skill") || !list.length ? "disabled" : ""}>Install manual</button>
      </div>`;
  const terpasangHtml = `
      <h3 class="skcat-h">Status terpasang</h3>
      <p class="desk-m skcat-note">Catatan lokal permintaan per akun — “Permintaan terkirim” /
        “Diminta hapus” bukan bukti skill terpasang/terhapus di server.</p>
      ${records.length === 0
        ? `<div class="desk-k desk-r desk-nowrap">
            <span class="desk-av" aria-hidden="true">${animalSvg("Kucing")}</span>
            <div class="grow"><b>Belum ada catatan skill</b>
            <div class="desk-m">${q ? "Tidak ada yang cocok dengan pencarian."
              : "Skill yang kamu minta install akan tercatat di sini."}</div></div></div>`
        : [...new Set(records.map(({ r }) => r.uuid))].map((uuid) => {
            const a = accountBy(uuid);
            return `<h4 class="skcat-h">${esc(a?.alias ?? "akun terhapus")}</h4>` +
              records.filter(({ r }) => r.uuid === uuid).map(({ r, i }) => `
              <div class="desk-k desk-r desk-nowrap skcat-row">
                ${a ? deskAvatarHtml(a) : `<span class="desk-av" aria-hidden="true">${animalSvg("Kucing")}</span>`}
                <div class="grow"><b class="ellipsis desk-block">${esc(r.skill)}</b>
                <div class="desk-m ellipsis">${esc(r.repo)} · ${esc(r.status)} · ${esc(fmtDate(r.at))}</div></div>
                ${r.status !== "Diminta hapus"
                  ? `<button class="desk-btn desk-danger skcat-btn" data-act="hapus-skill" data-arg="${i}">Hapus</button>` : ""}
              </div>`).join("");
          }).join("")}`;
  return page(`
    <h1 class="mob-only">Skill</h1>
    <p class="sub mob-only">Install skill terkenal ke akun tujuan lewat chat-nya.</p>
    <div class="desk-col skcat">
      <input class="desk-search" type="search" placeholder="Cari nama, repo, atau kegunaan skill"
        data-keep="skill-cari" value="${esc(skillCari)}" aria-label="Cari skill" />
      <div class="desk-r skcat-bar"><span>Pasang ke</span>${akunBtns}
        <span class="grow"></span>
        <button class="desk-btn skcat-btn ${skillTab === "katalog" ? "on" : ""}" data-act="skill-tab"
          data-arg="katalog" aria-pressed="${skillTab === "katalog"}">Katalog</button>
        <button class="desk-btn skcat-btn ${skillTab === "terpasang" ? "on" : ""}" data-act="skill-tab"
          data-arg="terpasang" aria-pressed="${skillTab === "terpasang"}">Terpasang</button>
      </div>
      ${skillTab === "katalog" ? katalogHtml : terpasangHtml}
    </div>`, "tugas");
}

/* ---------- Pengaturan / Keamanan / Tentang ---------- */
const menuRow = (icon: IconName, name: string, sub: string, act: string, arg = "",
                 extra = ""): string =>
  `<button class="menu-row" data-act="${act}" data-arg="${esc(arg)}">
     <span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
     <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
     <span class="muted small">${esc(sub)}</span></span>${extra || `<span class="chev" aria-hidden="true">${ico("chevron")}</span>`}</button>`;
const switchHtml = (on: boolean, act: string, label: string, disabled = false): string =>
  `<span class="switch ${on ? "on" : ""} ${disabled ? "off-disabled" : ""}" role="switch"
     aria-checked="${on}" aria-label="${esc(label)}" aria-disabled="${disabled}"
     data-act="${act}" tabindex="${disabled ? -1 : 0}"><i></i></span>`;

function pengaturanHtml(): string {
  const notif = snap?.settings?.replyNotificationEnabled ?? true;
  const autoApprove = snap?.settings?.autoApprove ?? false;
  const tema = themeMode();
  const temaLabel = tema === "terang" ? "Terang" : tema === "gelap" ? "Gelap" : "Sistem";
  const kunciOn = lock?.pinSet ?? false;
  const bioAvail = lock?.biometricStatus === "available";
  const val = (t: string): string => `<span class="desk-val">${esc(t)}</span>`;
  const history = backupStatus?.history ?? [];
  return page(`
    <h1 class="mob-only">Pengaturan</h1>
    <div class="settings-grid">
      ${menuRow("user", "Nama pengguna", userName() || "Belum diatur — sapaan generik", "buka-nama", "", val("Ubah"))}
      ${menuRow("moon", "Tema", "Terang, gelap, atau sistem", "buka-tema", "", val(temaLabel))}
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("bell")}</span>
        <span class="grow"><span class="name" style="display:block">Notifikasi</span>
        <span class="muted small">Pesan dan persetujuan</span></span>
        ${switchHtml(notif, "toggle-notif", "Notifikasi balasan")}</div>
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("lock")}</span>
        <span class="grow"><span class="name" style="display:block">Kunci PIN</span>
        <span class="muted small">${kunciOn ? "Aktif — PIN diminta saat aplikasi dibuka" : "Opsional"}</span></span>
        ${switchHtml(kunciOn, "toggle-kunci", "Kunci aplikasi")}</div>
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("fingerprint")}</span>
        <span class="grow"><span class="name" style="display:block">Biometrik</span>
        <span class="muted small">${bioAvail ? "Buka kunci tanpa mengetik PIN" : "Tidak tersedia di perangkat ini"}</span></span>
        ${switchHtml(lock?.biometricEnabled ?? false, "toggle-bio", "Sidik jari atau wajah", !kunciOn || !bioAvail)}</div>
      ${menuRow("backup", "Backup", "File terenkripsi", "buka-backup", "", val("Buat"))}
      ${menuRow("refresh", "Restore", "Dari file backup", "buka-pulihkan", "", val("Pilih file"))}
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("checkcheck")}</span>
        <span class="grow"><span class="name" style="display:block">Auto setujui</span>
        <span class="muted small">Tindakan jalan tanpa bertanya</span></span>
        ${switchHtml(autoApprove, "toggle-auto-approve", "Setujui otomatis")}</div>
      ${menuRow("shield", "Privasi", "Data ada di perangkat ini", "nav", "keamanan", val("Lihat"))}
      ${menuRow("info", "Tentang", `Muse Hub · versi ${APP_VERSION}`, "nav", "tentang", val("Info"))}
      <div class="mob-only">${menuRow("users", "Akun Terhubung", "Status dan kuota semua akun", "nav", "akunTerhubung")}</div>
      <div class="mob-only">${menuRow("file", "Catatan", "Lokal terenkripsi, tanpa sinkronisasi", "nav", "catatan")}</div>
      ${notif ? menuRow("bell", "Kirim notifikasi uji",
        "Meminta izin sistem bila belum diberikan, lalu menampilkan notifikasi uji",
        "uji-notif", "", val("Kirim")) : ""}
      ${kunciOn ? menuRow("key", "Kunci sekarang", "Kunci aplikasi saat ini juga",
        "kunci-sekarang", "", val("Kunci")) : ""}
    </div>
    <section class="desk-k desk-col riwayat-card" aria-label="Riwayat cadangan">
      <h3>Riwayat cadangan</h3>
      ${history.length ? `<div class="recent-grid">${history.slice(-4).reverse().map((h) => `
        <div class="desk-r desk-nowrap recent-row">
          <span class="desk-av desk-av-sm" aria-hidden="true">${refIco(h.ok ? "cek" : "jam", 18)}</span>
          <div class="grow"><b>Backup otomatis</b>
          <div class="desk-m">${esc(h.detail)}<br />${esc(secTimeLabel(h.at))}</div></div></div>`).join("")}</div>`
      : `<div class="recent-grid">
          <div class="desk-r desk-nowrap recent-row">
            <span class="desk-av desk-av-sm" aria-hidden="true">${refIco("cek", 18)}</span>
            <div><b>Backup otomatis</b>
            <div class="desk-m">${backupStatus ? "Belum pernah berjalan" : "Status belum terbaca"}<br />Lihat di Keamanan</div></div></div>
          <div class="desk-r desk-nowrap recent-row">
            <span class="desk-av desk-av-sm" aria-hidden="true">${refIco("cek", 18)}</span>
            <div><b>Backup manual</b>
            <div class="desk-m">File terenkripsi<br />Buat dari tombol Backup di atas</div></div></div>
        </div>`}
      <button class="desk-btn desk-self-start" data-act="nav" data-arg="keamanan">Buka Keamanan</button>
    </section>
    <p class="muted small">Sesi login dan riwayat tetap tersimpan terenkripsi
      di perangkat ini, baik kunci aplikasi aktif maupun tidak. Kunci aplikasi hanya menambah lapisan
      PIN/sidik jari saat membuka Muse Hub.</p>`, "pengaturan");
}

/* Status keamanan dari backend. Invoke gagal = toast + status error
   di panel, saklar tidak berubah pura-pura, UI tidak macet (timeout). */
async function secInvoke<T>(label: string, fn: () => Promise<T>): Promise<T | null> {
  try {
    const r = await withBusy(label, fn, { key: "keamanan", timeoutMs: 20_000 });
    secError = ""; return r;
  } catch (e) {
    secError = `${label} gagal. ${errText(e)}`;
    toast(secError); render(); return null;
  }
}
/* Pairing remote: invoke gagal (termasuk command belum ada di backend)
   tidak merusak halaman — statusnya jujur "belum tersedia" di panel. */
async function pairingInvoke<T>(label: string,
                                fn: () => Promise<T>): Promise<T | null> {
  try {
    const r = await withBusy(label, fn, { key: "keamanan", timeoutMs: 20_000 });
    pairingError = ""; return r;
  } catch (e) {
    pairingError = `${label} belum tersedia: ${errText(e)} ` +
      "Pairing remote belum bisa dipakai dari sini; panel keamanan lain tetap berfungsi.";
    toast(pairingError); render(); return null;
  }
}
async function loadPairingRequests(): Promise<void> {
  if (!remoteStatus?.enabled) { pairingRequests = null; return; }
  try {
    pairingRequests = normalizePairingRequests(await withTimeout(
      invoke<unknown>("remote_requests_list"), 15_000));
    pairingError = "";
  } catch (e) {
    pairingRequests = null;
    pairingError = `Permintaan pairing masuk belum tersedia: ${errText(e)} ` +
      "Belum bisa dipastikan ada/tidaknya permintaan yang menunggu.";
  }
}
async function refreshRemote(): Promise<void> {
  if (remoteLoading) return; // klik berulang tidak menumpuk request
  remoteLoading = true; render();
  try {
    try {
      remoteStatus = await withTimeout(
        invoke<RemoteAccessStatus>("remote_access_status"), 15_000);
    } catch { /* status lama dipertahankan, bukan dikarang baru */ }
    await loadPairingRequests();
  } finally {
    remoteLoading = false; render();
  }
}
async function loadSecStatus(announce = false): Promise<void> {
  if (secLoading) return;
  secLoading = true; render();
  const jobs: [string, () => Promise<void>][] = [
    ["Computer use", async () => {
      cuStatus = await withTimeout(invoke<ComputerUseStatus>("computer_use_status"), 15_000); }],
    ["Ekstensi browser", async () => {
      extStatus = await withTimeout(invoke<ExtensionBridgeStatus>("extension_bridge_status"), 15_000); }],
    ["Remote", async () => {
      remoteStatus = await withTimeout(invoke<RemoteAccessStatus>("remote_access_status"), 15_000); }],
    ["Backup otomatis", async () => {
      backupStatus = await withTimeout(invoke<BackupAutoStatus>("backup_auto_status"), 15_000); }],
  ];
  const failed: string[] = [];
  await Promise.all(jobs.map(async ([name, fn]) => {
    try { await fn(); } catch { failed.push(name); }
  }));
  await loadPairingRequests();
  secLoading = false;
  secError = failed.length
    ? `Status ${failed.join(", ")} belum bisa dibaca dari backend. Saklarnya nonaktif sampai status terbaca — coba muat ulang.`
    : "";
  if (announce && secError) toast(secError);
  render();
}

function secRowsHtml(): string {
  const busy = isBusy("keamanan") || secLoading;
  const srow = (icon: IconName, name: string, sub: string,
                st: { enabled: boolean } | null, act: string) =>
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
      <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
      <span class="muted small">${esc(secLoading && !st ? "Memuat status dari backend…" : sub)}</span></span>
      ${switchHtml(st?.enabled ?? false, act, name, busy || !st)}</div>`;
  const detail = (inner: string) => `<div class="sec-detail">${inner}</div>`;
  const retry = `<button class="btn soft sm ${secLoading ? "spin-ico" : ""}" data-act="sec-muat-ulang"
    ${busy ? "disabled" : ""} aria-busy="${secLoading}" aria-live="polite">${ico("refresh")} ${secLoading ? "Memuat ulang\u2026" : "Muat ulang status"}</button>`;
  // Token penuh hanya dari backend (memori saja): tampil sekali di
  // panelnya dengan tombol salin; tidak disimpan ke draft/log.
  const tokenRow = (kind: string, token?: string | null, hint?: string | null): string =>
    token ? `<div class="sec-item token-row"><span class="grow">
        <b>Token ${kind}</b>
        <span class="muted small token-val" style="display:block;overflow-wrap:anywhere">${esc(token)}</span></span>
        <button class="btn soft sm" data-act="salin-token" data-arg="${kind}">Salin token</button></div>`
      : hint ? `<p class="muted small">Token ${kind}: ${esc(hint)} (token penuh belum tersedia)</p>` : "";

  const cu = cuStatus;
  const cuDetail = !cu ? detail(retry) : detail(`
    <p class="muted small">Risiko: aksi yang kamu setujui benar-benar dijalankan di
      komputer ini (membuka aplikasi, mengetik, mengklik) atas namamu. Baca jenis dan
      detailnya baik-baik sebelum menyetujui; tolak yang tidak kamu kenali.
      Tidak ada aksi yang berjalan tanpa persetujuan eksplisitmu, dan setiap
      keputusan tercatat di audit log di bawah.</p>
    ${cu.platformSupported ? "" : `<p class="banner warn">Platform ini tidak didukung
      untuk eksekusi computer use. Permintaan tetap bisa diantrekan dan diputuskan,
      tetapi keputusan dicatat sebagai tidak didukung, bukan dijalankan.</p>`}
    <p class="muted small"><b>Antrean menunggu persetujuan (${cu.pending.length})</b></p>
    ${cu.pending.length === 0
      ? `<p class="muted small">Tidak ada aksi menunggu. Aksi tidak pernah berjalan tanpa persetujuanmu.</p>`
      : `<div class="sec-list">${cu.pending.map((a) => `
        <div class="sec-item"><span class="grow"><b>${esc(computerKindLabel(a.kind))}</b>
          <span class="muted small" style="display:block;overflow-wrap:anywhere">${esc(a.detail)}</span>
          <span class="muted small">Diminta ${esc(secTimeLabel(a.createdAt))}${expiryLabel(a.expiresAt, Date.now()) ? ` · ${esc(expiryLabel(a.expiresAt, Date.now()))}` : ""}</span></span>
          <button class="btn sm" data-act="cu-setujui" data-arg="${esc(a.id)}"
            ${busy ? "disabled" : ""}>Setujui</button>
          <button class="btn danger sm" data-act="cu-tolak" data-arg="${esc(a.id)}"
            ${busy ? "disabled" : ""}>Tolak</button></div>`).join("")}</div>`}
    <p class="muted small" style="margin-top:14px"><b>Uji minta aksi</b> — hanya masuk
      antrean di atas, tidak dieksekusi sebelum kamu menyetujuinya.</p>
    <div class="sec-form" role="group" aria-label="Jenis aksi">
      ${["open_app", "type_text", "click"].map((k) =>
        `<button class="chip sm ${cuKind === k ? "on" : ""}" data-act="cu-jenis"
          data-arg="${k}" aria-pressed="${cuKind === k}">${esc(computerKindLabel(k))}</button>`).join("")}
    </div>
    <div class="sec-form">
      <input class="sec-input" type="text" data-keep="sec-cu-detail" maxlength="500"
        aria-label="Detail aksi" autocomplete="off"
        placeholder="${cuKind === "open_app" ? "mis. Notepad" : cuKind === "type_text" ? "Teks yang akan diketik" : "mis. tombol Simpan"}"
        value="${esc(drafts.get("sec-cu-detail") ?? "")}" ${cu.enabled ? "" : "disabled"} />
      <button class="btn soft sm" data-act="cu-minta"
        ${busy || !cu.enabled ? "disabled" : ""}>Minta aksi (masuk antrean)</button>
    </div>
    ${cu.enabled ? "" : `<p class="muted small">Nyalakan Computer use dulu untuk meminta aksi.</p>`}
    <div class="sec-form" style="margin-top:14px">
      <button class="btn danger sm" data-act="cu-kill" ${busy ? "disabled" : ""}>
        Kill switch — matikan &amp; kosongkan antrean</button>
    </div>
    <p class="muted small" style="margin-top:14px"><b>Audit log terakhir</b></p>
    ${cu.audit.length === 0
      ? `<p class="muted small">Belum ada keputusan tercatat.</p>`
      : `<div class="sec-list">${cu.audit.slice(-10).reverse().map((a) => `
        <div class="sec-item"><span class="grow"><b>${esc(computerKindLabel(a.kind))}</b>
          <span class="muted small" style="display:block;overflow-wrap:anywhere">${esc(a.detail)}</span>
          <span class="muted small">${esc(secTimeLabel(a.at))}</span></span>
          <span class="badge">${esc(cleanSystemLabel(a.decision, "tercatat"))}</span></div>`).join("")}</div>`}`);

  const ext = extStatus;
  const extConn = extensionConnLabel(ext, Date.now());
  const extDetail = !ext ? detail(retry) : detail(`
    <p class="muted small">Bridge hanya mendengarkan di loopback (perangkat ini sendiri),
      bukan jaringan luar. Status bridge:
      ${ext.listening ? `mendengarkan${ext.port ? ` di port ${ext.port}` : ""}` : "tidak mendengarkan"}.</p>
    <div class="sec-item"><span class="grow"><b>Koneksi ekstensi</b>
      <span class="muted small" style="display:block">${esc(extConn.label)}</span></span>
      <span class="badge ${extConn.state === "terhubung" ? "ok" : extConn.state === "belum" ? "warn" : ""}">${
        extConn.state === "terhubung" ? "Terhubung" : extConn.state === "belum" ? "Belum terhubung" : "Belum diketahui"}</span></div>
    ${tokenRow("ekstensi", ext.token, ext.tokenHint)}
    <p class="muted small"><b>Pasang ekstensi lokal (Chrome/Edge/Brave)</b></p>
    <ol class="sec-steps">
      <li>Buka <code>chrome://extensions</code> di browser, aktifkan <b>Developer mode</b>.</li>
      <li>Klik <b>Load unpacked</b>, lalu pilih folder <code>extension/</code> dari Muse Hub
        (muat folder extension/ manual — ekstensi ini tidak dipasang otomatis dan
        tidak ada di toko ekstensi).</li>
      <li>Nyalakan saklar Ekstensi browser di atas, catat port yang tampil di panel ini.</li>
      <li>Klik ikon ekstensi Muse Hub Bridge, isi port + token ekstensi dari panel ini,
        lalu tekan <b>Cek koneksi</b>.</li>
      <li>Status di atas berubah jadi Terhubung hanya bila backend menerima heartbeat
        ekstensi; bila belum, periksa port dan tokennya.</li>
    </ol>
    <p class="muted small">Risiko &amp; batas jujur: siapa pun yang memegang token bisa
      menghubungi bridge lokal ini, jadi jangan bagikan tokennya. Token sekali pakai:
      tiap heartbeat sukses token berputar dan ekstensi menyimpan token berikutnya
      otomatis; token kedaluwarsa 10 menit bila tidak dipakai. Sesudah aplikasi
      dimulai ulang atau token ditolak, isi port + token baru di popup ekstensi.
      Izin ekstensi minimal (<code>activeTab</code> + <code>storage</code>, host hanya
      127.0.0.1), tanpa sinkronisasi cookie dan tidak membaca cookie.</p>`);

  const rem = remoteStatus;
  const remSessions = rem ? normalizeRemoteSessions(rem.sessions) : [];
  const remSessionKnown = rem != null &&
    (rem.sessions != null || rem.activeSession != null);
  const remSessionCount = remSessions.length ||
    (rem?.activeSession ? 1 : 0);
  const remOff = !rem?.enabled;
  const remDetail = !rem ? detail(retry) : detail(`
    <p class="muted small">${rem.listening
      ? `Mendengarkan di ${esc(rem.address ?? "alamat belum diketahui")} — loopback/LAN saja, bukan internet publik. Kode pairing dan persetujuanmu diperiksa backend; koneksi HTTP tanpa TLS, hanya di LAN tepercaya.`
      : "Tidak mendengarkan. Remote hanya membuka loopback/LAN, bukan internet publik."}</p>
    <div class="sec-item"><span class="grow"><b>Sesi remote</b>
      <span class="muted small" style="display:block">${!remSessionKnown
        ? "Backend belum melaporkan daftar sesi aktif, jadi ada/tidaknya sesi belum bisa dipastikan dari sini."
        : remSessionCount > 0
          ? `${remSessionCount} sesi aktif terhubung ke perangkat ini.`
          : "Tidak ada sesi aktif."}</span></span>
      <span class="badge ${remSessionKnown && remSessionCount > 0 ? "warn" : remSessionKnown ? "ok" : ""}">${
        !remSessionKnown ? "Belum diketahui" : remSessionCount > 0 ? "Sesi aktif" : "Tidak ada sesi"}</span></div>
    ${remSessions.length ? `<div class="sec-list">${remSessions.map((s) => `
      <div class="sec-item"><span class="grow"><b>${esc(s.deviceName || "Perangkat tanpa nama")}</b>
        <span class="muted small" style="display:block;overflow-wrap:anywhere">${
          [s.address, s.connectedAt != null ? `terhubung ${secTimeLabel(s.connectedAt)}` : "",
           s.lastSeenAt != null ? `terakhir terlihat ${secTimeLabel(s.lastSeenAt)}` : ""]
            .filter(Boolean).join(" · ") || "Detail sesi belum dilaporkan backend."}</span></span>
        <button class="btn danger sm" data-act="remote-sesi-cabut" data-arg="${esc(s.id)}"
          ${busy ? "disabled" : ""}>Cabut sesi</button></div>`).join("")}</div>`
      : remSessionKnown && remSessionCount > 0
        ? `<p class="muted small">Detail sesi (nama/alamat) belum dilaporkan backend,
            jadi sesi belum bisa dicabut satu per satu dari sini — matikan saklar
            Remote untuk memutus aksesnya.</p>` : ""}
    <p class="muted small"><b>Pairing dua sisi</b> — satu perangkat membuat kode,
      perangkat lain memasukkan kode itu, lalu pemilik perangkat ini menyetujui
      atau menolak permintaannya secara eksplisit. Tanpa persetujuan itu tidak
      ada sesi yang terbentuk. Pairing hanya bekerja di loopback/LAN yang sama;
      belum bisa lewat internet publik.</p>
    ${pairingError ? `<p class="banner warn" role="status">${esc(pairingError)}</p>` : ""}
    ${remOff ? `<p class="muted small">Nyalakan Remote dulu untuk membuat kode
      dan melihat permintaan masuk. Untuk bergabung ke perangkat lain, isi
      alamat + kode di bawah — Remote perangkat ini tidak perlu menyala.</p>` : `
    <div class="sec-form">
      <button class="btn soft sm" data-act="remote-buat-kode" ${busy ? "disabled" : ""}>
        Buat kode pairing</button>
      <button class="btn soft sm ${remoteLoading ? "spin-ico" : ""}" data-act="remote-muat-permintaan" ${busy || remoteLoading ? "disabled" : ""} aria-busy="${remoteLoading}" aria-live="polite">
        ${ico("refresh")} ${remoteLoading ? "Memuat ulang\u2026" : "Muat ulang permintaan &amp; sesi"}</button>
    </div>
    ${pairingCode ? `<div class="sec-item token-row"><span class="grow">
        <b>Kode pairing perangkat ini</b>
        <span class="muted small token-val" style="display:block;overflow-wrap:anywhere">${esc(pairingCode.code)}</span>
        ${expiryLabel(pairingCode.expiresAt, Date.now())
          ? `<span class="muted small">${esc(expiryLabel(pairingCode.expiresAt, Date.now()))}</span>` : ""}</span>
        <button class="btn soft sm" data-act="remote-salin-kode">Salin kode</button></div>
      <p class="muted small">Berikan kode ini hanya ke perangkat yang kamu percaya,
        lalu setujui permintaannya di bawah saat masuk.</p>` : ""}`}
    <div class="sec-form">
      <input class="sec-input" type="text" data-keep="sec-remote-address" maxlength="64"
        aria-label="Alamat tuan rumah LAN" autocomplete="off" inputmode="decimal"
        placeholder="Alamat tuan rumah LAN (mis. 192.168.1.10:4318)"
        value="${esc(drafts.get("sec-remote-address") ?? "")}" />
      <input class="sec-input" type="text" data-keep="sec-remote-code" maxlength="64"
        aria-label="Kode pairing dari perangkat lain" autocomplete="off"
        placeholder="Kode pairing dari perangkat lain"
        value="${esc(drafts.get("sec-remote-code") ?? "")}" />
      <button class="btn soft sm" data-act="remote-gabung" ${busy ? "disabled" : ""}>
        Kirim permintaan pairing</button>
    </div>
    <p class="muted small">Memasukkan kode hanya mengirim permintaan — sesi baru
      terbentuk sesudah disetujui eksplisit di perangkat pemilik kode. Koneksi ke
      tuan rumah memakai HTTP tanpa TLS di LAN tepercaya, jadi kode terlihat di
      jaringan lokal; alamat publik ditolak backend.</p>
    ${remOff ? "" : `
    <p class="muted small"><b>Permintaan pairing masuk${
      pairingRequests ? ` (${pairingRequests.length})` : ""}</b></p>
    ${pairingRequests == null
      ? `<p class="muted small">Daftar permintaan belum terbaca — muat ulang untuk memeriksa.</p>`
      : pairingRequests.length === 0
        ? `<p class="muted small">Tidak ada permintaan menunggu persetujuanmu.</p>`
        : `<div class="sec-list">${pairingRequests.map((r) => `
          <div class="sec-item"><span class="grow"><b>${esc(r.deviceName || "Perangkat tanpa nama")}</b>
            <span class="muted small" style="display:block">${
              [r.createdAt != null ? `diminta ${secTimeLabel(r.createdAt)}` : "",
               expiryLabel(r.expiresAt, Date.now())].filter(Boolean).join(" · ") ||
              "Waktu permintaan belum dilaporkan backend."}</span></span>
            <button class="btn sm" data-act="remote-permintaan-setujui" data-arg="${esc(r.id)}"
              ${busy ? "disabled" : ""}>Setujui</button>
            <button class="btn danger sm" data-act="remote-permintaan-tolak" data-arg="${esc(r.id)}"
              ${busy ? "disabled" : ""}>Tolak</button></div>`).join("")}</div>`}`}
    <p class="banner warn">Nyalakan hanya di jaringan yang dipercaya. Siapa pun di
      jaringan itu bisa mencoba menghubungi alamat di atas dan mengirim permintaan
      pairing — jangan setujui permintaan yang tidak kamu kenali. Remote belum
      membuka akses dari internet publik.</p>`);

  const bak = backupStatus;
  const bakDetail = !bak ? detail(retry) : detail(`
    <div class="sec-form" role="group" aria-label="Jadwal backup otomatis">
      ${(["harian", "mingguan"] as const).map((j) =>
        `<button class="chip sm ${normalizeBackupJadwal(bak.jadwal) === j ? "on" : ""}"
          data-act="jadwal-backup" data-arg="${j}" aria-pressed="${normalizeBackupJadwal(bak.jadwal) === j}"
          ${busy ? "disabled" : ""}>${backupJadwalLabel(j)}</button>`).join("")}
    </div>
    ${bak.waitingPassword ? `<p class="banner warn" role="status">Menunggu kata sandi backup —
      jadwal jatuh tempo, tetapi backup belum dibuat. Kata sandi tidak disimpan,
      jadi buat backup manual berkata sandi untuk menyelesaikannya.</p>
      <div class="sec-form"><button class="btn soft sm" data-act="buka-backup">
        Backup sekarang</button></div>` : ""}
    <p class="muted small">Terakhir berhasil: ${esc(secTimeLabel(bak.lastRunAt, "belum pernah"))}
      · Berikutnya: ${esc(bak.waitingPassword ? "menunggu kata sandi"
        : secTimeLabel(bak.nextRunAt, bak.enabled ? "belum dijadwalkan" : "mati"))}</p>
    <p class="muted small"><b>Riwayat</b></p>
    ${bak.history.length === 0
      ? `<p class="muted small">Belum pernah berjalan — riwayat masih kosong.</p>`
      : `<div class="sec-list">${bak.history.slice(-10).reverse().map((h) => `
        <div class="sec-item"><span class="grow">
          <span style="display:block;overflow-wrap:anywhere">${esc(h.detail)}</span>
          <span class="muted small">${esc(secTimeLabel(h.at))}</span></span>
          <span class="badge ${h.ok ? "ok" : h.detail.includes("menunggu kata sandi") ? "warn" : "err"}">${h.ok ? "Berhasil" : h.detail.includes("menunggu kata sandi") ? "Menunggu kata sandi" : "Gagal"}</span></div>`).join("")}</div>`}
    <p class="muted small">Kata sandi backup tidak pernah disimpan, jadi backup otomatis
      tidak bisa membuat file sendiri: saat jatuh tempo statusnya menunggu kata sandi
      sampai kamu membuat backup manual. Backup terenkripsi manual tetap tersedia di Pengaturan.</p>`);

  return `<div class="sec-groups">
    ${secError ? `<div class="banner err" role="alert">${esc(secError)}</div>` : ""}
    <div class="menu-group">
      ${srow("monitor", "Computer use", computerStatusLabel(cu), cu, "toggle-computer")}
      ${cuDetail}
    </div>
    <div class="menu-group">
      ${srow("grid", "Ekstensi browser", bridgeStatusLabel(ext), ext, "toggle-ekstensi")}
      ${extDetail}
    </div>
    <div class="menu-group">
      ${srow("globe", "Remote", remoteStatusLabel(rem), rem, "toggle-remote")}
      ${remDetail}
    </div>
    <div class="menu-group">
      ${srow("backup", "Backup otomatis", backupAutoLabel(bak),
        bak, "toggle-backup-auto")}
      ${bakDetail}
    </div></div>`;
}
function keamananHtml(): string {
  // Status izin sistem tidak bisa dibaca jujur dari WebView; jangan
  // mengarang "Diizinkan" dari Notification.permission.
  const notifStatus = "Diatur di perangkat";
  const busy = isBusy("keamanan") || secLoading;
  const row = (icon: IconName, name: string, sub: string, status: string): string =>
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
      <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
      <span class="muted small">${esc(sub)}</span></span>
      <span class="badge">${esc(status)}</span></div>`;
  const card = (name: string, sub: string, right: string): string =>
    `<div class="desk-k desk-r desk-nowrap sec-card">
      <div class="grow"><b>${name}</b><div class="desk-m">${esc(sub)}</div></div>${right}</div>`;
  const jadwal = backupStatus ? normalizeBackupJadwal(backupStatus.jadwal) : null;
  return page(`
    <div class="mob-only">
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
        ${row("monitor", "Akses dari jauh", "Diatur di bawah, mati secara bawaan",
          remoteStatus ? (remoteStatus.enabled ? "Aktif" : "Mati") : "Belum terbaca")}
      </div>
      <h2>Izin aplikasi</h2>
      <div class="menu-group">
        ${row("globe", "Internet", "Untuk meneruskan pesan ke Muse", online ? "Terhubung" : "Tidak terhubung")}
        ${row("camera", "Kamera & mikrofon", "Foto lampiran dan dikte suara di chat, hanya saat kamu memakainya",
          micCtor() ? "Diminta saat dipakai" : "Mikrofon tidak tersedia di perangkat ini")}
        ${row("bell", "Notifikasi", "Periksa di Pengaturan perangkat > Aplikasi > Muse Hub > Notifikasi", notifStatus)}
        ${row("fingerprint", "Sidik jari / wajah", "Untuk membuka kunci aplikasi",
          lock?.biometricStatus === "available" ? "Tersedia" : "Tidak tersedia")}
        ${row("monitor", "Screenshot", "Tangkapan layar diizinkan di aplikasi ini. " +
          "Isi chat bisa ikut tertangkap — hati-hati saat membagikannya", "Diizinkan")}
      </div>
      <h2>Fitur sensitif (semua mati secara bawaan)</h2>
    </div>
    <div class="sec-grid desk-only">
      ${card("Data lokal", "Akun dan chat di perangkat ini",
        `<span class="desk-val">Terenkripsi</span>`)}
      ${card("Remote", "Akses dari jauh",
        switchHtml(remoteStatus?.enabled ?? false, "toggle-remote", "Remote", busy || !remoteStatus))}
      ${card("Izin aplikasi", "Hanya yang dibutuhkan",
        `<span class="desk-val">Di perangkat</span>`)}
      ${card("Ekstensi browser", "Buatan sendiri, izin minimal",
        switchHtml(extStatus?.enabled ?? false, "toggle-ekstensi", "Ekstensi browser", busy || !extStatus))}
      ${card("Backup otomatis", backupStatus?.waitingPassword
          ? "Menunggu kata sandi — backup belum dibuat"
          : "Terenkripsi, sesuai jadwal",
        switchHtml(backupStatus?.enabled ?? false, "toggle-backup-auto", "Backup otomatis", busy || !backupStatus))}
      ${card("Jadwal backup", "Ketuk untuk mengganti",
        `<button class="desk-btn" data-act="jadwal-backup"
          data-arg="${jadwal === "harian" ? "mingguan" : "harian"}"
          ${busy || !backupStatus ? "disabled" : ""}>${jadwal ? backupJadwalLabel(jadwal) : "Belum terbaca"}</button>`)}
      ${card("Computer use", "Aksi di komputer ini, wajib persetujuan",
        switchHtml(cuStatus?.enabled ?? false, "toggle-computer", "Computer use", busy || !cuStatus))}
      ${card("Telemetri", "Tidak ada pelacakan pemakaian",
        `<span class="desk-val">Tidak ada</span>`)}
    </div>
    <section class="desk-k desk-col ketentuan" aria-label="Panduan keamanan dan privasi">
      <h3>Panduan keamanan &amp; privasi</h3>
      <p class="desk-m">Singkatnya: datamu tinggal di perangkat ini, fitur sensitif mati secara bawaan, dan kamu yang memegang kendali. Ini cara memakainya dengan aman:</p>
      <div class="ketentuan-grid">
        <p><b>1. Data di perangkatmu.</b> Akun, riwayat chat, catatan, dan pengaturan disimpan terenkripsi di perangkat ini — tidak disalin ke server penulis dan tidak ada telemetri/pelacakan pemakaian. Pesan yang kamu kirim diteruskan ke Muse lewat internet, jadi isi chat tetap tunduk pada ketentuan layanan Muse.</p>
        <p><b>2. Login hanya lewat jendela resmi.</b> Muse Hub tidak pernah meminta kata sandi Muse di dalam aplikasi. Login selalu membuka jendela Muse resmi untuk akun itu; kalau ada yang meminta kata sandi di tempat lain, jangan isi. Sesi tiap akun terpisah — akun satu tidak bisa melihat sesi akun lain.</p>
        <p><b>3. Kunci aplikasinya.</b> Aktifkan PIN (dan sidik jari/wajah bila tersedia) di Pengaturan supaya orang yang memegang perangkatmu tidak bisa membuka Muse Hub. PIN yang lupa tidak bisa dipulihkan oleh kami — simpan baik-baik.</p>
        <p><b>4. Backup = kunci cadanganmu.</b> File backup terenkripsi dengan kata sandi yang kamu buat. Simpan file dan kata sandinya di tempat berbeda yang aman; tanpa kata sandi, backup tidak bisa dibuka siapa pun, termasuk kami. Uji restore sesekali supaya yakin cadangannya sehat.</p>
        <p><b>5. Fitur sensitif: nyalakan seperlunya saja.</b> Remote, ekstensi browser, dan computer use mati secara bawaan. Nyalakan hanya saat dipakai, hanya di jaringan yang kamu percaya, lalu matikan lagi. Computer use selalu meminta persetujuanmu per aksi dan tercatat di audit log — baca dulu sebelum menyetujui.</p>
        <p><b>6. Skill dari GitHub itu kode orang lain.</b> Baca isi repo sebelum memasang, utamakan repo yang jelas pemiliknya, dan jangan pasang skill yang meminta data di luar kebutuhanmu. Kalau ragu, jangan pasang.</p>
        <p><b>7. Izin &amp; screenshot.</b> Kamera, mikrofon, dan notifikasi hanya dipakai saat kamu menggunakannya; atur ulang kapan saja di pengaturan perangkat. Tangkapan layar diizinkan di aplikasi ini, jadi isi chat bisa ikut tertangkap — periksa sebelum membagikan gambar layar.</p>
        <p><b>8. Kalau sesi berakhir.</b> Akun yang logout atau sesinya habis cukup login lagi dari tombol <b>Login lagi</b> di detail akun/chat — riwayatnya tetap ada. Kalau perangkat hilang, ganti kata sandi akun Muse-mu dan cabut sesi dari layanan Muse.</p>
      </div>
    </section>
    <h2 class="desk-only">Panel fitur sensitif</h2>
    ${secRowsHtml()}`);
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
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("file")}</span>
        <span class="grow"><span class="name" style="display:block">Lisensi</span>
        <span class="muted small">Apache-2.0</span></span></div>
      <div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico("heart")}</span>
        <span class="grow"><span class="name" style="display:block">Atribusi</span>
        <span class="muted small">Berdasarkan proyek open source multi-agent-account-manager (Apache-2.0)</span></span></div>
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

/* ---------- palet perintah Ctrl K (Tahap 4) ----------
   Cari halaman/akun/grup/aksi nyata; menjalankan aksi yang sama
   dengan tombolnya lewat handle(), bukan jalur kedua. */
interface PaletItem { id: string; label: string; sub: string;
  act: string; arg: string }
let paletShown: PaletItem[] = [];
function paletItems(): PaletItem[] {
  const halaman: [string, string][] = [
    ["beranda", "Beranda"], ["akun", "Chat"], ["grup", "Grup"],
    ["broadcast", "Broadcast"], ["tugas", "Aktivitas"],
    ["skill", "Skill"], ["keamanan", "Keamanan"],
    ["pengaturan", "Pengaturan"],
  ];
  return [
    ...halaman.map(([arg, label]) => ({
      id: `halaman:${arg}`, label, sub: "Halaman", act: "nav", arg })),
    ...accounts().map((a) => ({
      id: `akun:${a.uuid}`, label: a.alias,
      sub: `Akun · ${[statusOf(a).label, a.role].filter(Boolean).join(" · ")}`,
      act: a.authState === "authenticated" ? "chat-akun" : "detail-akun",
      arg: a.uuid })),
    ...groups().map((g) => ({
      id: `grup:${g.id}`, label: g.name,
      sub: `Grup · ${g.members.length} akun`, act: "chat-grup", arg: g.id })),
    { id: "aksi:tambah-akun", label: "Tambah akun", sub: "Aksi",
      act: "nav", arg: "tambahAkun" },
    { id: "aksi:buat-grup", label: "Buat grup", sub: "Aksi",
      act: "nav", arg: "buatGrup" },
    { id: "aksi:akun-terhubung", label: "Akun Terhubung", sub: "Aksi",
      act: "nav", arg: "akunTerhubung" },
    { id: "aksi:catatan", label: "Catatan", sub: "Aksi · lokal terenkripsi",
      act: "nav", arg: "catatan" },
    { id: "aksi:tema-terang", label: "Tema terang", sub: "Aksi · ganti tema",
      act: "pilih-tema", arg: "terang" },
    { id: "aksi:tema-gelap", label: "Tema gelap", sub: "Aksi · ganti tema",
      act: "pilih-tema", arg: "gelap" },
    { id: "aksi:tema-sistem", label: "Tema sistem", sub: "Aksi · ganti tema",
      act: "pilih-tema", arg: "sistem" },
    { id: "aksi:backup-sekarang", label: "Backup sekarang",
      sub: "Aksi · backup terenkripsi berkata sandi",
      act: "buka-backup", arg: "" },
    { id: "aksi:keamanan-backup", label: "Keamanan backup",
      sub: "Aksi · jadwal dan riwayat backup otomatis",
      act: "nav", arg: "keamanan" },
  ];
}
function paletHtml(): string {
  if (!paletOpen) { paletShown = []; return ""; }
  paletShown = filterPalette(paletItems(), paletQuery);
  if (paletIndex >= paletShown.length) paletIndex = Math.max(0, paletShown.length - 1);
  const activeId = paletShown[paletIndex] ? `palet-opt-${paletIndex}` : "";
  return `<div class="overlay palet-overlay" data-act="palet-overlay">
    <div class="palet" role="dialog" aria-modal="true" aria-label="Palet perintah">
      <input class="palet-input" type="text" data-keep="palet-cari"
        value="${esc(paletQuery)}" placeholder="Cari halaman, akun, grup, atau aksi…"
        aria-label="Cari perintah" role="combobox" aria-expanded="true"
        aria-controls="palet-list" aria-activedescendant="${activeId}"
        autocomplete="off" />
      <div class="palet-list" id="palet-list" role="listbox" aria-label="Hasil perintah">
        ${paletShown.length ? paletShown.map((i, idx) => `
          <button class="palet-opt ${idx === paletIndex ? "on" : ""}"
            id="palet-opt-${idx}" role="option" aria-selected="${idx === paletIndex}"
            data-act="palet-pilih" data-arg="${esc(i.id)}">
            <span class="grow ellipsis"><b>${esc(i.label)}</b>
            <span class="desk-m desk-block ellipsis">${esc(i.sub)}</span></span>
          </button>`).join("")
        : `<p class="sub" role="status" style="padding:14px">Tidak ada yang cocok dengan “${esc(paletQuery)}”.</p>`}
      </div>
      <p class="desk-m palet-hint">Panah atas/bawah untuk memilih · Enter untuk membuka · Esc untuk menutup</p>
    </div></div>`;
}
function openPalet(): void {
  if (screen.name === "boot" || screen.name === "mulai" ||
      screen.name === "terkunci") return;
  const a = document.activeElement as HTMLElement | null;
  paletReturn = a && a !== document.body
    ? { act: a.dataset?.act ?? "", arg: a.dataset?.arg ?? "",
        keep: a.dataset?.keep ?? "" } : null;
  paletOpen = true; paletQuery = ""; paletIndex = 0;
  drafts.set("palet-cari", "");
  render();
  app.querySelector<HTMLInputElement>("[data-keep='palet-cari']")?.focus();
}
function closePalet(restoreFocus = true): void {
  paletOpen = false; paletQuery = ""; paletIndex = 0;
  drafts.delete("palet-cari");
  render();
  if (!restoreFocus || !paletReturn) return;
  const { act, arg, keep } = paletReturn;
  paletReturn = null;
  const el = keep
    ? app.querySelector<HTMLElement>(`[data-keep="${CSS.escape(keep)}"]`)
    : act ? app.querySelector<HTMLElement>(
        `[data-act="${CSS.escape(act)}"][data-arg="${CSS.escape(arg)}"]`)
      : null;
  el?.focus();
}
function runPaletItem(item: PaletItem | undefined): void {
  if (!item) return;
  closePalet(false);
  void handle(item.act, item.arg, document.body);
}

/* ---------- render (jaga isi input + fokus + scroll chat) ---------- */
let lastScreenKey = "";
let lastHtml = "";
function render(): void {
  // Sheet/palet/layar kunci tidak boleh tertutup webview login:
  // sembunyikan login view (sesi utuh, buka lagi via Login lagi).
  if ((sheet || paletOpen || screen.name === "boot" ||
      screen.name === "terkunci") && loginViewUuid()) hideLoginView();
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
  // Scroller nyata desktop non-chat (.desk-scroll) + panel samping:
  // dulu tidak dipulihkan, tiap render balik ke atas.
  const deskScroll = app.querySelector<HTMLElement>(".desk-scroll");
  const prevDeskTop = deskScroll?.scrollTop ?? 0;
  const sideScroll = app.querySelector<HTMLElement>(".desk-side");
  const prevSideTop = sideScroll?.scrollTop ?? 0;
  const deskDistBottom = deskScroll
    ? deskScroll.scrollHeight - deskScroll.scrollTop - deskScroll.clientHeight
    : 0;
  // Identitas chat saat ini; ganti akun/grup mulai di bawah.
  const chatKeyNow = screen.name === "chatPribadi" ? `pribadi:${screen.uuid}`
    : screen.name === "chatGrup" ? `grup:${screen.id}`
    : screen.name === "broadcast" ? "broadcast" : "";
  const chatChanged = !!chatKeyNow && chatKeyNow !== lastChatKey;
  if (chatChanged) {
    chatStick = screen.name !== "broadcast"; chatNewBelow = false;
    lastMsgSig = "";
  }
  if (chatKeyNow) lastChatKey = chatKeyNow;
  // Posisi user sebelum DOM diganti menentukan nempel/tidak, bukan
  // tebakan sesudahnya. Ambang 100px dari bawah.
  const wasBottom = forceChatBottom || chatChanged && chatStick ||
    (chatScroll
      ? chatScroll.scrollHeight - chatScroll.scrollTop - chatScroll.clientHeight <= 100
      : screen.name === "broadcast" && deskScroll ? deskDistBottom <= 100
      : chatStick);
  if (chatKeyNow && sameScreen) chatStick = wasBottom;
  // Pesan/stream baru saat user membaca di atas: jangan tarik turun,
  // tampilkan tombol Pesan baru. Tanda tangan = jumlah + pesan
  // terakhir (id/status/panjang isi) chat yang sedang dibuka.
  const grupIdNow = screen.name === "chatGrup" ? screen.id : "";
  const sigMsgs = screen.name === "chatPribadi" ? directMsgs(screen.uuid)
    : grupIdNow
      ? groups().find((g) => g.id === grupIdNow)?.messages ?? []
    : screen.name === "broadcast" && broadcastRun
      ? broadcastRun.uuids.flatMap((u) => directMsgs(u).slice(-1)) : [];
  const msgSig = chatKeyNow
    ? `${sigMsgs.length}:${sigMsgs.slice(-3).map((m) =>
        `${m.id}/${m.status}/${(m.content ?? "").length}`).join("|")}` : "";
  if (chatKeyNow && sameScreen && !wasBottom && lastMsgSig &&
      msgSig !== lastMsgSig) chatNewBelow = true;
  if (wasBottom) chatNewBelow = false;
  if (chatKeyNow) lastMsgSig = msgSig;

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
    case "akunTerhubung": html = akunTerhubungHtml(); break;
    case "catatan": html = catatanHtml(); break;
  }
  const fullHtml = desktopShellHtml(html) + sheetHtml() + paletHtml() +
    (toastText ? `<div class="toast" role="status">${esc(toastText)}</div>` : "");
  // Snapshot/event duplikat saat idle: HTML sama = DOM tidak
  // dibangun ulang (fokus, scroll, dan memori tidak churn).
  if (fullHtml === lastHtml) return;
  lastHtml = fullHtml;
  app.innerHTML = fullHtml;

  if (focusKey) {
    const el = app.querySelector<HTMLInputElement | HTMLTextAreaElement>(
      `[data-keep="${CSS.escape(focusKey)}"]`);
    if (el) {
      // preventScroll: fokus composer tidak boleh menggeser scroller.
      el.focus({ preventScroll: true });
      if (selStart != null) { try { el.setSelectionRange(selStart, selStart); } catch { /* abaikan */ } }
    }
  }
  const cs = app.querySelector<HTMLElement>("#chat-scroll");
  const ds = app.querySelector<HTMLElement>(".desk-scroll");
  const sd = app.querySelector<HTMLElement>(".desk-side");
  if (sd && prevSideTop > 0) sd.scrollTop = prevSideTop;
  // Pemulihan INSTAN (tanpa scroll-behavior smooth di CSS): elemen
  // baru mulai di 0, animasi smooth dari atas yang diinterupsi
  // render berikutnya adalah akar loncat ke chat pertama (0.9.39).
  if (cs) {
    cs.scrollTop = wasBottom ? cs.scrollHeight : prevScrollTop;
    if (wasBottom) requestAnimationFrame(() => {
      if (cs.isConnected && chatStick) cs.scrollTop = cs.scrollHeight;
    });
  } else if (ds && screen.name === "broadcast" &&
      (forceChatBottom || (sameScreen && wasBottom))) {
    ds.scrollTop = ds.scrollHeight;
    requestAnimationFrame(() => {
      if (ds.isConnected && chatStick) ds.scrollTop = ds.scrollHeight;
    });
  } else if (ds && sameScreen && prevDeskTop > 0) {
    // Layar non-chat sama dirender ulang (snapshot/klik/refresh):
    // posisi .desk-scroll dipertahankan, tidak lompat ke atas.
    ds.scrollTop = prevDeskTop;
  } else if (sameScreen && prevWinScroll > 0) {
    window.scrollTo(0, prevWinScroll);
  }
  forceChatBottom = false;
  syncDesktopLayout();
}

/* ---------- snapshot masuk ---------- */
// 0.9.42 scroll mulus: teks stream hanya mem-patch isi
// #chat-scroll, bukan innerHTML penuh (shell/panel/composer/blur
// tidak dibangun ulang tiap potongan stream). Status terminal &
// snapshot tetap render penuh agar bilah/panel ikut segar.
let streamQueued = false;
function scheduleStreamRender(): void {
  if (streamQueued) return;
  streamQueued = true;
  requestAnimationFrame(() => {
    streamQueued = false;
    const cs = app.querySelector<HTMLElement>("#chat-scroll");
    if (screen.name !== "chatGrup" || !cs || sheet || paletOpen) {
      render(); return;
    }
    const g = groups().find((x) => x.id === (screen as { id: string }).id);
    if (!g) { render(); return; }
    const prevTop = cs.scrollTop;
    const prevH = cs.scrollHeight;
    cs.innerHTML = msgsHtml(g.messages, { group: true,
      retryAct: "retry-grup", retryArg: g.id, chatKey: `grup:${g.id}` });
    lastHtml = ""; // cache HTML penuh tidak lagi mewakili DOM
    if (chatStick) cs.scrollTop = cs.scrollHeight;
    else {
      cs.scrollTop = prevTop;
      if (cs.scrollHeight > prevH && !chatNewBelow) {
        chatNewBelow = true;
        cs.insertAdjacentHTML("afterend", pesanBaruHtml());
      }
    }
  });
}
// User scroll manual: perbarui nempel-bawah. Sampai di bawah =
// tombol Pesan baru hilang (dihapus langsung, tanpa render penuh).
// 0.9.41 scrollbar desktop: thumb hanya tampak saat container
// di-hover (CSS) atau sedang scrolling (kelas mh-scrolling,
// hilang 800ms sesudah scroll berhenti). Pasif + capture agar
// semua scroller kena tanpa mengganggu scroll nempel bawah.
const scrollingUntil = new WeakMap<HTMLElement, number>();
document.addEventListener("scroll", (e) => {
  const el = e.target as HTMLElement;
  if (el instanceof HTMLElement) {
    // 0.9.42: jangan clear/set timer tiap event scroll (churn di
    // jalur scroll); satu timer per elemen, expiry diperpanjang.
    const until = Date.now() + 800;
    const had = scrollingUntil.has(el);
    scrollingUntil.set(el, until);
    if (!had) {
      el.classList.add("mh-scrolling");
      const tick = (): void => {
        const left = (scrollingUntil.get(el) ?? 0) - Date.now();
        if (left > 0) { window.setTimeout(tick, left); return; }
        scrollingUntil.delete(el);
        el.classList.remove("mh-scrolling");
      };
      window.setTimeout(tick, 800);
    }
  }
  const isChat = el.id === "chat-scroll";
  const isBroadcast = screen.name === "broadcast" &&
    el.classList?.contains("desk-scroll");
  if (!isChat && !isBroadcast) return;
  const dist = el.scrollHeight - el.scrollTop - el.clientHeight;
  chatStick = dist <= 100;
  if (chatStick && chatNewBelow) {
    chatNewBelow = false;
    app.querySelector(".pesan-baru")?.remove();
    lastHtml = "";
  }
}, { capture: true, passive: true });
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
  // 0.9.39: eskalasi backend (probe/URL/cookie gagal) tampil
  // sebagai banner berkode + Coba lagi di chat bawaan, bukan
  // web nempel/putih kosong diam.
  for (const ae of next.accountErrors ?? []) {
    if (/^MH-LOGIN-1[01]\b/.test((ae.message ?? "").trim())) {
      loginErrors.set(ae.uuid, errText(ae.message));
      if (pendingLoginUuid === ae.uuid ||
          (screen.name === "detailAkun" && screen.uuid === ae.uuid) ||
          (screen.name === "chatPribadi" && screen.uuid === ae.uuid)) {
        pendingLoginUuid = "";
        screen = { name: "chatPribadi", uuid: ae.uuid };
      }
    }
  }
  for (const a of next.accounts ?? []) {
    const before = prevAuth.get(a.uuid);
    if (before && before !== "authenticated" && a.authState === "authenticated" &&
        (pendingLoginUuid === a.uuid || before !== "unknown")) {
      loginErrors.delete(a.uuid);
      toast(`Login berhasil — ${a.alias} terhubung.`);
      if (pendingLoginUuid === a.uuid) {
        pendingLoginUuid = "";
        // 0.9.38: sesudah login chat bawaan tampil, webview login
        // disembunyikan backend (mode native).
        screen = { name: "chatPribadi", uuid: a.uuid };
      }
      // 0.9.40/0.9.41: login baru terbukti + kuota belum
      // diketahui/basi = sinkron kuota senyap sekali, tidak
      // menunggu sinkron manual/berkala.
      if (quotaNeedsSync([a], Date.now()) && !isBusy("kuota"))
        void syncQuota(true);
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
function go(s: Screen): void {
  // 0.9.43: pindah halaman apa pun (Beranda/Grup/Broadcast/
  // Aktivitas/Skill/chat akun lain/detail lain) menyembunyikan
  // webview login tanpa logout; kembali via Login lagi akun itu.
  hideLoginView();
  stopMic(); screen = s; mentionOpenFor = ""; render(); window.scrollTo(0, 0);
  if (s.name === "keamanan") void loadSecStatus(true);
  if (s.name === "catatan" && catatanList === null) void loadCatatan();
}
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
  // Kirim sendiri selalu turun ke pesan terakhir, walau sedang
  // membaca riwayat di atas.
  forceChatBottom = true; chatStick = true; chatNewBelow = false;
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
  if (act === "palet-overlay") { if (e.target === el) closePalet(); return; }
  if (el.getAttribute("aria-disabled") === "true") return;
  void handle(act, arg, el);
});
document.addEventListener("keydown", (e) => {
  const el = e.target as HTMLElement;
  if ((e.ctrlKey || e.metaKey) && !e.altKey &&
      e.key.toLowerCase() === "k") {
    e.preventDefault();
    if (paletOpen) closePalet(); else openPalet();
    return;
  }
  if (paletOpen) {
    if (e.key === "Escape") { e.preventDefault(); closePalet(); return; }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      paletIndex = paletteNextIndex(paletIndex,
        e.key === "ArrowDown" ? 1 : -1, paletShown.length);
      render();
      app.querySelector(`#palet-opt-${paletIndex}`)
        ?.scrollIntoView({ block: "nearest" });
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      runPaletItem(paletShown[paletIndex]);
      return;
    }
  }
  if ((e.key === "Enter" || e.key === " ") && el.getAttribute("role") === "switch" &&
      el.getAttribute("aria-disabled") !== "true") {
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
  if (keep === "grup-cari") { grupCari = el.value; render(); }
  if (keep === "terhubung-cari") { terhubungCari = el.value; render(); }
  if (keep === "catatan-cari") { catatanCari = el.value; render(); }
  if (keep === "catatan-isi") render(); // counter karakter hidup
  if (keep === "palet-cari") {
    paletQuery = el.value; paletIndex = 0; render(); }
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
    case "pesan-baru": {
      forceChatBottom = true; chatStick = true; chatNewBelow = false;
      render(); return;
    }
    case "toggle-side":
      sideTutup = !sideTutup;
      localStorage.setItem("mh-panel-akun-tutup", sideTutup ? "1" : "0");
      render(); return;
    case "win-min": case "win-max": case "win-close": {
      try {
        const w = getCurrentWindow();
        if (act === "win-min") await w.minimize();
        else if (act === "win-close") await w.close();
        else { await w.toggleMaximize(); winMax = await w.isMaximized(); render(); }
      } catch { toast("Kontrol jendela belum tersedia di perangkat ini."); }
      return;
    }
    case "muat-ulang": {
      if (reloading) return;
      reloading = true; render();
      try {
        await refresh();
        // 0.9.43: Muat ulang desktop juga menyinkronkan kuota bila
        // belum diketahui/basi (dulu hanya refresh snapshot, tombol
        // sinkron hanya mobile, jadi kuota bisa macet belum
        // diketahui). Gagal tampil jujur berkode + HTTP persis.
        if (quotaNeedsSync(accounts(), Date.now())) await syncQuota(false);
        if (screen.name === "keamanan") void loadSecStatus(true);
      } catch { toast("Muat ulang gagal. Periksa koneksi lalu coba lagi."); }
      finally { reloading = false; render(); }
      return;
    }
    case "salin-token": {
      const token = arg === "remote" ? remoteStatus?.token : extStatus?.token;
      if (!token) { toast("Token belum tersedia dari backend."); return; }
      try { await navigator.clipboard.writeText(token); toast("Token disalin."); }
      catch { toast("Token tidak bisa disalin otomatis. Salin manual dari panel."); }
      return;
    }
    case "nav": navTo(arg); return;
    case "boot-retry": void boot(); return;
    case "mulai":
      localStorage.setItem("mh-pernah-mulai", "1"); go({ name: "beranda" }); return;
    case "detail-akun": go({ name: "detailAkun", uuid: arg }); return;
    case "chat-akun": go({ name: "chatPribadi", uuid: arg }); return;
    case "chat-grup": go({ name: "chatGrup", id: arg }); return;
    case "akun-filter": akunFilter = arg as typeof akunFilter; render(); return;
    case "pilih-hewan":
      formAnimal = arg; if (arg) formAvatar = "";
      if (!arg) formAvatar = ""; render(); return;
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
      broadcastRun = { at: Date.now(), uuids, prompt, base: Object.fromEntries(
        uuids.map((u) => [u, directMsgs(u).at(-1)?.id ?? ""])) };
      forceChatBottom = true; chatStick = true; chatNewBelow = false;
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
    case "skill-tab": skillTab = arg === "terpasang" ? "terpasang" : "katalog"; render(); return;
    case "skill-kategori": skillKategori = arg; render(); return;
    case "pasang-skill": {
      // Arg = URL katalog; tanpa arg = form manual.
      const kat = SKILL_CATALOG.find((k) => k.url === arg);
      const parsed = parseGithubRepo(kat?.url ?? drafts.get("skill-repo") ?? "");
      const skill = (kat?.name ?? drafts.get("skill-nama") ?? "").trim()
        || parsed?.repo || "";
      const target = accounts().find((a) => a.uuid === skillAccount &&
        a.authState === "authenticated")
        ?? accounts().find((a) => a.authState === "authenticated");
      if (!parsed) { toast("Link repo harus https://github.com/pemilik/repo"); return; }
      if (!target) { toast("Belum ada akun terhubung untuk tujuan skill."); return; }
      go({ name: "chatPribadi", uuid: target.uuid });
      const accepted = await sendChat("direct", target.uuid,
        { text: skillInstallMessage(parsed.url),
          optionKey: `skill:${target.uuid}:${Date.now()}` });
      if (accepted) {
        saveSkillRecords([{ uuid: target.uuid, repo: `${parsed.owner}/${parsed.repo}`,
          repoUrl: parsed.url, skill, status: "Permintaan terkirim",
          at: Date.now() }, ...skillRecords()]);
        toast(`Permintaan install skill terkirim ke ${target.alias}.`);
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
        { text: skillRemoveMessage(rec.repoUrl || `https://github.com/${rec.repo}`),
          optionKey: `skill-hapus:${rec.uuid}:${Date.now()}` });
      if (accepted) {
        rec.status = "Diminta hapus"; saveSkillRecords(records);
        toast("Permintaan hapus skill terkirim.");
      } else toast("Permintaan hapus gagal terkirim.");
      render(); return;
    }
    case "mic": toggleMic(arg); return;
    case "buka-palet": openPalet(); return;
    case "palet-pilih":
      runPaletItem(paletShown.find((i) => i.id === arg)); return;
    case "catatan-muat-ulang": await loadCatatan(); return;
    case "catatan-baru":
      catatanForm = { id: null, pin: false };
      drafts.set("catatan-judul", ""); drafts.set("catatan-isi", "");
      render();
      app.querySelector<HTMLInputElement>("#catatan-judul")?.focus();
      return;
    case "catatan-edit": {
      const n = catatanList?.find((x) => x.id === arg);
      if (!n) return;
      catatanForm = { id: n.id, pin: n.pin };
      drafts.set("catatan-judul", n.judul); drafts.set("catatan-isi", n.isi);
      render();
      app.querySelector<HTMLInputElement>("#catatan-judul")?.focus();
      return;
    }
    case "catatan-batal":
      catatanForm = null;
      drafts.delete("catatan-judul"); drafts.delete("catatan-isi");
      render(); return;
    case "catatan-form-pin":
      if (catatanForm) catatanForm.pin = !catatanForm.pin;
      render(); return;
    case "catatan-simpan": {
      if (!catatanForm || isBusy("catatan")) return;
      const judul = drafts.get("catatan-judul") ?? "";
      const isi = drafts.get("catatan-isi") ?? "";
      const err = noteError(judul, isi, catatanList?.length ?? 0,
        catatanForm.id === null);
      if (err) { toast(err); return; }
      try {
        catatanList = await withBusy("Menyimpan catatan…", () =>
          invoke<Catatan[]>("catatan_simpan",
            { id: catatanForm!.id, judul, isi, pin: catatanForm!.pin }),
          { key: "catatan", timeoutMs: 15_000 });
        catatanForm = null; catatanError = "";
        drafts.delete("catatan-judul"); drafts.delete("catatan-isi");
        toast("Catatan tersimpan terenkripsi di perangkat ini.");
      } catch (e) { toast(`Catatan belum tersimpan. ${errText(e)}`); }
      render(); return;
    }
    case "catatan-pin": {
      const n = catatanList?.find((x) => x.id === arg);
      if (!n || isBusy("catatan")) return;
      try {
        catatanList = await withBusy("Menyimpan catatan…", () =>
          invoke<Catatan[]>("catatan_simpan",
            { id: n.id, judul: n.judul, isi: n.isi, pin: !n.pin }),
          { key: "catatan", timeoutMs: 15_000 });
        toast(n.pin ? "Sematan catatan dilepas." : "Catatan disematkan.");
      } catch (e) { toast(`Sematan belum berubah. ${errText(e)}`); }
      render(); return;
    }
    case "catatan-hapus": {
      const n = catatanList?.find((x) => x.id === arg);
      if (!n) return;
      sheet = { kind: "konfirmasi", judul: "Hapus catatan ini?",
        isi: `“${n.judul || "Tanpa judul"}” akan dihapus dari perangkat ini. Tindakan ini tidak bisa dibatalkan.`,
        tombol: "Hapus catatan", busyKey: "catatan",
        aksi: () => void (async () => {
          try {
            catatanList = await withBusy("Menghapus catatan…", () =>
              invoke<Catatan[]>("catatan_hapus", { id: n.id }),
              { key: "catatan", timeoutMs: 15_000 });
            if (catatanForm?.id === n.id) catatanForm = null;
            toast("Catatan dihapus.");
          } catch (e) { toast(`Catatan belum terhapus. ${errText(e)}`); }
          closeSheet(); render();
        })() };
      render(); return;
    }
    case "sec-muat-ulang": await loadSecStatus(true); return;
    case "cu-jenis": cuKind = arg; render(); return;
    case "cu-minta": {
      const detail = (drafts.get("sec-cu-detail") ?? "").trim();
      const err = computerDetailError(cuKind, detail);
      if (err) { toast(err); return; }
      const r = await secInvoke("Meminta aksi computer use", () =>
        invoke<ComputerUseStatus>("computer_use_request",
          { kind: cuKind, detail }));
      if (r) { cuStatus = r; drafts.set("sec-cu-detail", "");
        toast("Aksi masuk antrean — belum dieksekusi, menunggu persetujuanmu."); }
      render(); return;
    }
    case "cu-setujui": case "cu-tolak": {
      const approve = act === "cu-setujui";
      const r = await secInvoke(approve ? "Menyetujui aksi" : "Menolak aksi", () =>
        invoke<ComputerUseStatus>("computer_use_resolve", { id: arg, approve }));
      if (r) { cuStatus = r;
        toast(approve
          ? (r.platformSupported ? "Aksi disetujui — backend menjalankannya, hasilnya tercatat di audit log."
                                 : "Aksi disetujui, tetapi platform ini tidak didukung — dicatat, tidak dijalankan.")
          : "Aksi ditolak."); }
      render(); return;
    }
    case "cu-kill": {
      const r = await secInvoke("Kill switch computer use", () =>
        invoke<ComputerUseStatus>("computer_use_kill"));
      if (r) { cuStatus = r;
        toast("Computer use mati dan antrean dikosongkan."); }
      render(); return;
    }
    case "remote-buat-kode": {
      if (!remoteStatus?.enabled) { toast("Nyalakan Remote dulu."); return; }
      const r = await pairingInvoke("Membuat kode pairing", () =>
        invoke<unknown>("remote_pairing_create_code"));
      if (r != null) {
        // Hasilnya RemoteAccessStatus penuh; segarkan status sekalian.
        if (typeof r === "object" && "enabled" in r)
          remoteStatus = r as RemoteAccessStatus;
        pairingCode = normalizePairingCode(r);
        if (pairingCode) toast("Kode pairing dibuat — berikan hanya ke perangkat yang kamu percaya.");
        else { pairingError = "Kode pairing belum tersedia: backend tidak " +
          "mengembalikan kode yang bisa ditampilkan."; toast(pairingError); }
      }
      render(); return;
    }
    case "remote-salin-kode": {
      if (!pairingCode) { toast("Belum ada kode pairing. Buat kode dulu."); return; }
      try { await navigator.clipboard.writeText(pairingCode.code);
        toast("Kode pairing disalin."); }
      catch { toast("Kode tidak bisa disalin otomatis. Salin manual dari panel."); }
      return;
    }
    case "remote-gabung": {
      // Sisi tamu: Remote perangkat ini tidak perlu menyala.
      const address = (drafts.get("sec-remote-address") ?? "").trim();
      if (!address) {
        toast("Isi alamat tuan rumah LAN dulu, mis. 192.168.1.10:4318."); return; }
      const code = (drafts.get("sec-remote-code") ?? "").trim();
      const err = pairingCodeError(code);
      if (err) { toast(err); return; }
      const r = await pairingInvoke("Mengirim permintaan pairing", () =>
        invoke<unknown>("remote_pairing_join", { address, code }));
      if (r != null) { drafts.set("sec-remote-code", "");
        const state = (r as { state?: string }).state;
        toast(`Permintaan pairing terkirim (status: ${state ?? "menunggu"}) — ` +
          "menunggu persetujuan eksplisit di perangkat pemilik kode, belum terhubung.");
        await refreshRemote(); }
      render(); return;
    }
    case "remote-muat-permintaan": await refreshRemote(); return;
    case "remote-permintaan-setujui": case "remote-permintaan-tolak": {
      const approve = act === "remote-permintaan-setujui";
      const r = await pairingInvoke(
        approve ? "Menyetujui permintaan pairing" : "Menolak permintaan pairing",
        () => invoke<unknown>("remote_request_resolve", { id: arg, approve }));
      if (r != null) {
        toast(approve ? "Permintaan pairing disetujui."
                      : "Permintaan pairing ditolak.");
        await refreshRemote();
      }
      render(); return;
    }
    case "remote-sesi-cabut": {
      const r = await pairingInvoke("Mencabut sesi remote", () =>
        invoke<unknown>("remote_session_revoke", { id: arg }));
      if (r != null) { toast("Sesi remote dicabut."); await refreshRemote(); }
      render(); return;
    }
    case "toggle-remote": case "toggle-ekstensi":
    case "toggle-computer": case "toggle-backup-auto": {
      if (isBusy("keamanan") || secLoading) return;
      const cur = act === "toggle-remote" ? remoteStatus
        : act === "toggle-ekstensi" ? extStatus
        : act === "toggle-computer" ? cuStatus : backupStatus;
      if (!cur) { toast("Status belum terbaca dari backend. Muat ulang status dulu."); return; }
      const label = act === "toggle-remote" ? "Remote"
        : act === "toggle-ekstensi" ? "Ekstensi browser"
        : act === "toggle-computer" ? "Computer use" : "Backup otomatis";
      const apply = async (enabled: boolean): Promise<boolean> => {
        let ok = false;
        if (act === "toggle-computer") {
          const r = await secInvoke(`${enabled ? "Menyalakan" : "Mematikan"} computer use`, () =>
            invoke<ComputerUseStatus>("computer_use_set_enabled", { enabled }));
          if (r) { cuStatus = r; ok = true; }
        } else if (act === "toggle-ekstensi") {
          const r = await secInvoke(`${enabled ? "Menyalakan" : "Mematikan"} ekstensi browser`, () =>
            invoke<ExtensionBridgeStatus>("extension_bridge_set_enabled", { enabled }));
          if (r) { extStatus = r; ok = true; }
        } else if (act === "toggle-remote") {
          const r = await secInvoke(`${enabled ? "Menyalakan" : "Mematikan"} remote`, () =>
            invoke<RemoteAccessStatus>("remote_access_set_enabled", { enabled }));
          if (r) { remoteStatus = r; ok = true;
            if (!enabled) { pairingCode = null; pairingRequests = null;
              pairingError = ""; }
            else void loadPairingRequests().then(() => render()); }
        } else {
          const jadwal = normalizeBackupJadwal(backupStatus?.jadwal ?? "harian");
          const r = await secInvoke(`${enabled ? "Menyalakan" : "Mematikan"} backup otomatis`, () =>
            invoke<BackupAutoStatus>("backup_auto_set", { enabled, jadwal }));
          if (r) { backupStatus = r; ok = true; }
        }
        render(); return ok;
      };
      if (cur.enabled) { if (await apply(false)) toast(`${label} mati.`);
        render(); return; }
      // Menyalakan fitur sensitif wajib persetujuan eksplisit.
      sheet = { kind: "konfirmasi", judul: `Aktifkan ${label}?`,
        isi: act === "toggle-computer"
          ? "Computer use buatan sendiri. Setiap aksi tetap wajib persetujuanmu satu per satu sebelum dieksekusi, dan Kill switch bisa mematikannya kapan saja."
          : act === "toggle-remote"
          ? "Remote hanya membuka loopback/LAN dengan kode pairing sekali pakai dan persetujuan eksplisitmu, bukan internet publik. Koneksi HTTP tanpa TLS — nyalakan hanya di jaringan yang dipercaya."
          : act === "toggle-ekstensi"
          ? "Bridge ekstensi hanya mendengarkan di loopback perangkat ini, izin minimal, tanpa sinkronisasi cookie. Ekstensi belum terpasang — muat folder extension/ manual."
          : "Backup otomatis mengingatkan sesuai jadwal yang dipilih. Kata sandi backup tidak disimpan, jadi saat jatuh tempo statusnya menunggu kata sandi sampai kamu membuat backup manual berkata sandi — backup tidak diklaim jadi sebelum itu. Riwayatnya tampil di panel ini.",
        tombol: "Setujui dan aktifkan",
        aksi: () => { closeSheet();
          void apply(true).then((ok) => { if (ok) toast(`${label} aktif.`); }); } };
      render(); return;
    }
    case "jadwal-backup": {
      if (!backupStatus || isBusy("keamanan")) return;
      const jadwal = normalizeBackupJadwal(arg);
      const r = await secInvoke("Mengatur jadwal backup otomatis", () =>
        invoke<BackupAutoStatus>("backup_auto_set",
          { enabled: backupStatus!.enabled, jadwal }));
      if (r) { backupStatus = r;
        toast(`Jadwal backup otomatis: ${backupJadwalLabel(jadwal).toLowerCase()}.`); }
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
      formAvatar = ""; formBg = "";
      formAnimal = a?.avatarChoice && AVATAR_ANIMALS.includes(a.avatarChoice)
        ? a.avatarChoice : "";
      formBgColor = "";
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
          profileAvatarUrl: formAnimal ? null : formAvatar || null,
          avatarChoice: formAnimal || (formAvatar ? "unggah" : "muse"),
          backgroundUrl: formBg || null,
        }));
      if (updated) applySnapshot(updated);
      const shown = await openLogin(baru.uuid);
      if (!shown)
        toast("Akun tersimpan, tetapi jendela login gagal dibuka. Coba lagi dari detail akun.");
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
          profileAvatarUrl: formAnimal ? null
            : formAvatar || (a?.avatarChoice === "unggah" || !a?.avatarChoice
              ? a?.profileAvatarUrl || null : null),
          avatarChoice: formAnimal || (formAvatar ||
            ((a?.avatarChoice === "unggah" || !a?.avatarChoice) &&
              a?.profileAvatarUrl) ? "unggah" : "muse"),
          backgroundUrl: formBg || a?.backgroundUrl || null,
        }));
      if (r) { applySnapshot(r); toast("Profil tersimpan."); go({ name: "detailAkun", uuid: arg }); }
      return;
    }
    case "login-akun":
      await openLogin(arg);
      return;
    case "tutup-login": {
      // Tutup manual: webview disembunyikan saja, sesi/progres
      // login tidak dihapus, tidak logout. 0.9.45: toast sukses
      // hanya sesudah backend konfirmasi hide (dulu toast
      // optimistis menutupi invoke yang ditolak ACL).
      const closed = await hideLoginView();
      render();
      toast(closed
        ? "Jendela login ditutup. Sesi tidak dihapus — buka lagi lewat Login lagi."
        : "Jendela login belum bisa ditutup (MH-LOGIN-12). Ketuk Tutup lagi.");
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
    else scheduleStreamRender();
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
  scheduleStreamRender();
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
void (async () => {
  try {
    const w = getCurrentWindow();
    winMax = await w.isMaximized();
    await w.onResized(async () => {
      const m = await w.isMaximized().catch(() => winMax);
      if (m !== winMax) { winMax = m; render(); }
    });
    render();
  } catch { /* bukan jendela desktop: kontrol jendela tidak aktif */ }
})();
void boot();
