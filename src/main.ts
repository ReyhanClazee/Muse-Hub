import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./styles.css";
import { ico, type IconName } from "./icons";
import { accountLabel, errorCode as chatErrorCode, errorText, quotaSyncMessage, greeting } from "./chat_logic";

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
interface Msg {
  id: string; role: string; senderName?: string | null; content: string;
  createdAtMs?: number; status: string; error?: string | null; stageLabel?: string | null;
  media?: unknown[] | null;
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
  accounts: Account[]; groupChats: GroupChat[];
  directChats: { accountUuid: string; messages: Msg[] }[];
  activeAccount?: { providerId: string; uuid: string } | null;
  settings?: { replyNotificationEnabled?: boolean; replySoundEnabled?: boolean } | null;
  notice?: string | null;
  accountErrors?: { providerId: string; uuid: string; message: string }[];
}
interface LockState {
  pinSet: boolean; locked: boolean; biometricEnabled: boolean;
  retryAfterSecs?: number; biometricStatus?: string;
}
interface Attachment { name: string; mimeType: string; dataBase64: string; size: number }

/* ---------- state UI ---------- */
type Tab = "beranda" | "akun" | "grup" | "tugas" | "pengaturan";
type Screen =
  | { name: "boot" } | { name: "mulai" } | { name: "terkunci" }
  | { name: Tab }
  | { name: "tambahAkun" } | { name: "editProfil"; uuid: string }
  | { name: "detailAkun"; uuid: string } | { name: "chatPribadi"; uuid: string }
  | { name: "buatGrup" } | { name: "chatGrup"; id: string }
  | { name: "keamanan" } | { name: "tentang" };

let screen: Screen = { name: "boot" };
let snap: Snapshot | null = null;
let lock: LockState | null = null;
let bootError = "";
let busy = "";                       // label aksi berjalan ("" = tidak)
let toastText = ""; let toastTimer = 0;
let online = navigator.onLine;
let akunFilter: "semua" | "terhubung" | "belum" = "semua";
let akunCari = "";
let tugasTab: "aktif" | "selesai" = "aktif";
let pinEntry = ""; let lockMsg = ""; let lockShake = false; let lockCountdown = 0; let countdownTimer = 0;
const drafts = new Map<string, string>();            // teks input per kunci layar
const attachMap = new Map<string, Attachment[]>();   // lampiran per kunci chat
const mentionTarget = new Map<string, string | null>(); // grup: uuid target / null=Semua
const submissionIds = new Map<string, { content: string; id: string }>(); // idempotensi kirim grup
let mentionOpenFor = "";                              // kunci chat yang daftar @-nya terbuka
// form profil (tambah/edit)
let formAvatar = ""; let formBg = ""; let formColor = "#3b3fd6";
let grupSelected = new Set<string>(); let grupMode = "parallel";
// overlay
type Sheet =
  | { kind: "lampirkan"; chatKey: string }
  | { kind: "buatPin" } | { kind: "matikanKunci" } | { kind: "backup" } | { kind: "pulihkan" }
  | { kind: "tema" } | { kind: "namaPengguna" }
  | { kind: "konfirmasi"; judul: string; isi: string; tombol: string; aksi: () => void }
  | null;
let sheet: Sheet = null;
let sheetError = "";
let restoreContent = ""; let restoreFileName = "";
let restorePreview: { exportedAtMs?: number; accounts: number; groups: number;
  directChats: number } | null = null;
const prevAuth = new Map<string, string>();  // deteksi login berhasil
let pendingLoginUuid = "";                   // akun yang baru diminta login

const AVATAR_COLORS = ["#3b3fd6", "#7c3aed", "#12805c", "#d97706"];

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
  "MH-LOCK-07": "PIN dan ulangannya tidak sama.",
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
function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return new Promise<T>((res, rej) => {
    const t = window.setTimeout(() => rej(new Error("MH-LOAD-01")), ms);
    p.then((v) => { window.clearTimeout(t); res(v); },
           (e) => { window.clearTimeout(t); rej(e); });
  });
}
async function run<T>(label: string, fn: () => Promise<T>): Promise<T | null> {
  busy = label; render();
  try { return await fn(); }
  catch (e) { toast(errText(e)); return null; }
  finally { busy = ""; render(); }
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
  void invoke("set_app_theme", { mode: m === "sistem" ? "system" : dark ? "dark" : "light", effectiveDark: dark })
    .catch(() => undefined);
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
// Pesan bekerja yang sudah digantikan balasan final pengirim yang sama
// adalah placeholder lama: tidak menampilkan mengetik/status bekerja.
function superseded(msgs: Msg[], i: number): boolean {
  const m = msgs[i];
  return msgs.slice(i + 1).some((n) => n.role !== "user" &&
    (n.senderName || "") === (m.senderName || "") && !WORKING.has(n.status) &&
    cleanContent(n.content ?? "") !== "");
}
function chatWorking(msgs: Msg[], alias?: string): boolean {
  return msgs.some((m, i) => WORKING.has(m.status) && !superseded(msgs, i) &&
    (alias === undefined || m.role === "user" || m.senderName === alias));
}
function isWorking(a: Account): boolean {
  if (chatWorking(directMsgs(a.uuid))) return true;
  return groups().some((g) => g.messages.some((m, i) =>
    WORKING.has(m.status) && m.senderName === a.alias && !superseded(g.messages, i)));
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
  // quotaPercent dari backend = sisa kuota (bukan terpakai).
  if (a.quotaPercent != null) return `Sisa kuota ${Math.round(a.quotaPercent)}%`;
  const q = cleanQuotaText(a.quotaText);
  // Placeholder loading lama tidak boleh tampil selamanya.
  if (q && q !== "Menyinkronkan kuota…" && q !== "Kuota cukup") return q;
  return "Kuota belum diketahui";
}
const quotaSyncedLabel = (ms?: number | null): string =>
  ms ? `Terakhir disinkronkan ${fmtTime(ms)}` : "";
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
    <p class="sub">Semua akun Muse kamu,<br />dalam satu tempat yang aman di HP ini.</p>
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
    <button class="btn" data-act="pin-buka" ${pinEntry.length < 4 || lockCountdown > 0 || busy ? "disabled" : ""}>
      ${busy ? "Membuka…" : "Buka"}</button>
    ${bio ? `<button class="btn soft" data-act="pin-bio" ${busy ? "disabled" : ""}>Pakai sidik jari atau wajah</button>` : ""}
  </main>`;
}

/* ---------- navigasi bawah ---------- */
const TABS: { id: Tab; label: string; icon: IconName }[] = [
  { id: "beranda", label: "Beranda", icon: "home" },
  { id: "akun", label: "Akun", icon: "user" },
  { id: "grup", label: "Grup", icon: "message" },
  { id: "tugas", label: "Tugas", icon: "list" },
  { id: "pengaturan", label: "Pengaturan", icon: "gear" },
];
const navHtml = (active: Tab): string =>
  `<nav class="bottom-nav" aria-label="Navigasi utama"><div class="inner">${TABS.map((t) =>
    `<button data-act="nav" data-arg="${t.id}" class="${t.id === active ? "on" : ""}"
      aria-current="${t.id === active ? "page" : "false"}">
      <span class="ico" aria-hidden="true">${ico(t.icon)}</span>${t.label}</button>`).join("")}
  </div></nav>`;
const page = (inner: string, tab?: Tab): string =>
  `<main class="page ${tab ? "" : "no-nav"}">${offlineBanner()}${inner}</main>${tab ? navHtml(tab) : ""}`;

/* ---------- Beranda ---------- */
function berandaHtml(): string {
  const list = accounts();
  const withQuota = list.filter((a) => a.quotaPercent != null);
  const avg = withQuota.length
    ? Math.round(withQuota.reduce((s, a) => s + (a.quotaPercent ?? 0), 0) / withQuota.length) : null;
  const working = list.filter(isWorking).length;
  const lastSynced = Math.max(0, ...list.map((a) => a.quotaSyncedAtMs ?? 0));
  const syncing = busy === "Menyinkronkan kuota…";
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
    <div class="row"><div class="grow"><h1>${esc(greeting(userName()))}</h1><p class="sub">${esc(tanggal)}</p></div>
      <button class="icon-btn" data-act="sync-kuota" aria-label="Sinkronkan kuota" ${busy ? "disabled" : ""}>${ico("refresh")}</button></div>
    <section class="hero-card" aria-label="Ringkasan kuota">
      <div class="lbl">Rata-rata sisa kuota</div>
      <div class="big">${avg != null ? `${avg}%` : "—"}</div>
      ${avg != null ? `<div class="bar"><i style="width:${Math.min(100, Math.max(0, avg))}%"></i></div>`
        : `<p class="lbl" style="margin:10px 0">Kuota belum diketahui — belum ada data kuota dari akun mana pun.</p>`}
      ${syncing ? `<p class="lbl" style="margin:8px 0 0">Menyinkronkan kuota…</p>`
        : lastSynced ? `<p class="lbl" style="margin:8px 0 0">${esc(quotaSyncedLabel(lastSynced))}</p>` : ""}
      <div class="hero-stats">
        <div><b>${list.length}</b><span>akun Muse</span></div>
        <div><b>${groups().length}</b><span>grup</span></div>
        <div><b>${working}</b><span>sedang bekerja</span></div>
      </div>
    </section>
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
    <h1>Akun</h1><p class="sub">${accounts().length} akun Muse tersimpan di HP ini.</p>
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
  const bgImg = formBg || safeImg(a?.backgroundUrl);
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
    <div class="field"><label>Warna avatar</label>
      <div class="color-row">${AVATAR_COLORS.map((c) =>
        `<button class="swatch ${formColor === c ? "on" : ""}" style="background:${c}"
          data-act="pilih-warna" data-arg="${c}" aria-label="Warna avatar ${c}"
          aria-pressed="${formColor === c}"></button>`).join("")}</div></div>
    ${mode === "tambah" ? `<div class="card" style="margin-bottom:16px">
      <b class="row" style="gap:8px">${ico("lock")} Sesi terpisah</b>
      <p class="sub small" style="margin-top:6px">Setiap akun punya sesi login sendiri yang
      tersimpan terenkripsi di HP ini. Akun lain tidak bisa melihat sesinya.</p></div>` : ""}
    <button class="btn block" data-act="${mode === "tambah" ? "simpan-tambah" : "simpan-edit"}"
      data-arg="${esc(a?.uuid ?? "")}" ${busy ? "disabled" : ""}>
      ${busy ? esc(busy) : mode === "tambah" ? "Mulai login Muse" : "Simpan perubahan"}</button>
    <input type="file" id="file-gambar" accept="image/*" hidden aria-hidden="true" />`);
}

/* ---------- detail akun ---------- */
function detailAkunHtml(uuid: string): string {
  const a = accountBy(uuid);
  if (!a) return page(`<div class="topbar">${backBtn("akun")}<span class="title">Akun</span></div>
    ${emptyHtml("user", "Akun tidak ditemukan", "Akun ini mungkin sudah dihapus.")}`);
  const st = statusOf(a); const err = accountError(uuid);
  const bg = safeImg(a.backgroundUrl); const d = a.quotaDetail;
  const quotaRow = (label?: string | null, value?: string | null, sub?: string | null,
                    used?: number | null): string => !label && !value ? "" : `
    <div style="margin-top:12px"><div class="row"><span class="grow"><b>${esc(label ?? "")}</b>
      ${sub ? `<span class="muted small" style="display:block">${esc(sub)}</span>` : ""}</span>
      <b>${esc(value ?? (used != null ? `${Math.round(used)}% terpakai` : ""))}</b></div>
    ${used != null ? `<div class="bar light"><i style="width:${Math.min(100, Math.max(0, used))}%"></i></div>` : ""}</div>`;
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
      ${a.quotaSyncedAtMs ? `<p class="sub small">${esc(quotaSyncedLabel(a.quotaSyncedAtMs))}</p>` : ""}
      ${d ? quotaRow(cleanLabel(d.planLabel), cleanLabel(d.planValue), cleanLabel(d.planSubtext), d.planUsedPercent)
           + quotaRow(cleanLabel(d.extraLabel), cleanLabel(d.extraValue), cleanLabel(d.extraSubtext), d.extraUsedPercent) : ""}
    </section>
    <div class="stack" style="margin-top:16px">
      <button class="btn block" data-act="chat-akun" data-arg="${esc(uuid)}">${ico("message")} Buka chat pribadi</button>
      <button class="btn soft block" data-act="login-akun" data-arg="${esc(uuid)}" ${busy ? "disabled" : ""}>
        ${a.authState === "authenticated" ? "Buka Muse" : "Login ulang"}</button>
      <button class="btn ghost block" data-act="edit-akun" data-arg="${esc(uuid)}">${ico("pencil")} Edit profil</button>
      <button class="btn ghost block" data-act="logout-akun" data-arg="${esc(uuid)}" ${busy ? "disabled" : ""}>Keluar</button>
      <button class="btn danger block" data-act="hapus-akun" data-arg="${esc(uuid)}" ${busy ? "disabled" : ""}>Hapus akun</button>
    </div>`);
}

/* ---------- chat (pribadi & grup) ---------- */
// Bubble gaya WhatsApp: rapat mengikuti isi, jam kecil kanan bawah,
// ekor di pesan pertama kelompok. Isi kosong saat bekerja = indikator
// mengetik saja, bukan bubble kosong besar.
const cleanContent = (s: string): string =>
  s.replace(/\r\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
function msgHtml(m: Msg, opts: { group: boolean; retryAct: string; retryArg: string },
                 prev?: Msg, next?: Msg): string {
  const me = m.role === "user";
  const senderRaw = m.senderName || (me ? "" : "Muse");
  const senderAcc = accountByName(senderRaw);
  const sender = senderAcc ? label(senderAcc) : senderRaw;
  const content = cleanContent(m.content ?? "");
  const hasAtt = Array.isArray(m.media) && m.media.length > 0;
  const av = !me && opts.group
    ? avatarHtml(senderAcc ?? ({ alias: sender || "?" } as Account), "sm") : "";
  // Bubble masuk kosong (nama+jam saja) tidak pernah ditampilkan:
  // statusnya diwakili indikator mengetik / banner error.
  if (!me && !content && !hasAtt) {
    if (m.status !== "error" && m.status !== "needs_auth") return "";
  }
  const first = !prev || prev.role !== m.role ||
    (opts.group && (prev.senderName || "") !== (m.senderName || ""));
  const att = hasAtt
    ? `<div class="att">${ico("paperclip")} ${m.media!.length} lampiran</div>` : "";
  // Centang mengikuti status balasan berikutnya, bukan status lokal
  // pesan user yang selalu done: gagal = peringatan, bekerja = jam.
  const replyStatus = next && next.role !== "user" ? next.status : m.status;
  const tick = !me ? ""
    : WORKING.has(replyStatus) ? ico("clock", "tick-ico")
    : replyStatus === "error" || replyStatus === "needs_auth" ? ico("alert", "tick-ico")
    : ico("checkcheck", "tick-ico done");
  const metaText = [fmtTime(m.createdAtMs),
    m.status === "queued" ? "antre" : m.status === "sending" ? "mengirim"
    : m.status === "waiting_approval" ? "menunggu persetujuan"
    : m.status === "needs_auth" ? "perlu login ulang" : ""].filter(Boolean).join(" \u00b7 ");
  const senderHtml = !me && opts.group && sender && first
    ? `<div class="sender">${esc(sender)}</div>` : "";
  const bubble = `<div class="bubble ${first ? "tail" : ""}">${senderHtml}${att}` +
    `<span class="msg-text">${esc(content)}</span>` +
    `<span class="meta">${esc(metaText)}${tick}</span></div>`;
  let html = !me && !content && !hasAtt ? ""
    : `<div class="msg-row ${me ? "me" : ""} ${first ? "first" : ""}">${av}${bubble}</div>`;
  if (m.status === "error" || m.status === "needs_auth") {
    html += `<div class="msg-err"><div class="banner err" style="margin:0" role="alert">
      <span class="grow">${m.status === "needs_auth"
        ? "Sesi berakhir, perlu login ulang untuk melanjutkan."
        : (() => { const code = chatErrorCode(m.error ?? "", content !== "");
            // MH-KIRIM-01 = belum terkirim: jangan awali "belum tersinkron"
            // yang kontradiktif.
            const prefix = code === "MH-KIRIM-01" ? ""
              : content ? "Balasan belum lengkap. " : "Balasan belum tersinkron. ";
            return `${prefix}${esc(errorText(code))} (${code})`; })()}</span>
      <button class="btn sm soft" data-act="${opts.retryAct}" data-arg="${esc(opts.retryArg)}"
        data-msg="${esc(m.id)}" ${busy ? "disabled" : ""}>Coba lagi</button></div></div>`;
  }
  return html;
}
// Indikator mengetik selalu di paling bawah, satu per pengirim, dan
// hilang begitu balasan final pengirim itu sudah ada sesudahnya.
function typingHtml(msgs: Msg[], group: boolean): string {
  const seen = new Set<string>(); let html = "";
  msgs.forEach((m, i) => {
    if (m.role === "user" || !(m.status === "streaming" || m.status === "sending")) return;
    if (cleanContent(m.content ?? "") !== "" || superseded(msgs, i)) return;
    const senderRaw = m.senderName || "Muse";
    if (seen.has(senderRaw)) return;
    seen.add(senderRaw);
    const senderAcc = accountByName(senderRaw);
    const sender = senderAcc ? label(senderAcc) : senderRaw;
    const av = group
      ? avatarHtml(senderAcc ?? ({ alias: sender } as Account), "sm") : "";
    html += `<div class="typing" role="status">${av}` +
      `<span class="typing-bubble"><span class="tdots"><i></i><i></i><i></i></span></span>` +
      `<span>${esc(sender)} sedang mengetik</span></div>`;
  });
  return html;
}
const msgsHtml = (msgs: Msg[], opts: { group: boolean; retryAct: string; retryArg: string }): string =>
  msgs.map((m, i) => msgHtml(m, opts, msgs[i - 1], msgs[i + 1])).join("") + typingHtml(msgs, opts.group);
const accountByName = (name: string): Account | undefined =>
  accounts().find((a) => a.alias === name || label(a) === name);

function composerHtml(chatKey: string, placeholder: string, sendAct: string, sendArg: string,
                      disabled = false): string {
  const atts = attachMap.get(chatKey) ?? [];
  return `<div class="composer">
    ${mentionOpenFor === chatKey ? mentionHtml(chatKey) : ""}
    ${atts.length ? `<div class="attach-chips">${atts.map((f, i) =>
      `<span class="attach-chip">${ico("paperclip")} <span class="ellipsis">${esc(f.name)}</span> ${fmtSize(f.size)}
        <button data-act="hapus-lampiran" data-arg="${esc(chatKey)}" data-idx="${i}"
          aria-label="Hapus lampiran ${esc(f.name)}">${ico("x")}</button></span>`).join("")}</div>` : ""}
    <div class="box">
      <button class="icon-btn" data-act="buka-lampirkan" data-arg="${esc(chatKey)}"
        aria-label="Lampirkan" ${disabled ? "disabled" : ""}>${ico("paperclip")}</button>
      <textarea data-keep="chat:${esc(chatKey)}" rows="1" placeholder="${esc(placeholder)}"
        aria-label="Tulis pesan" ${disabled ? "disabled" : ""}>${esc(drafts.get(`chat:${chatKey}`) ?? "")}</textarea>
      <button class="send-btn" data-act="${sendAct}" data-arg="${esc(sendArg)}"
        aria-label="Kirim pesan" ${disabled || busy ? "disabled" : ""}>${ico("send")}</button>
    </div></div>`;
}
function mentionHtml(chatKey: string): string {
  const g = groups().find((x) => `grup:${x.id}` === chatKey);
  if (!g) return "";
  const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
  return `<div class="mention-box" role="listbox" aria-label="Sebut anggota">
    <button data-act="mention-pilih" data-arg="${esc(chatKey)}" data-uuid="">@Semua — semua anggota</button>
    ${members.map((a) => `<button data-act="mention-pilih" data-arg="${esc(chatKey)}"
      data-uuid="${esc(a.uuid)}">${avatarHtml(a, "sm")} @${esc(label(a))}</button>`).join("")}</div>`;
}

function chatPribadiHtml(uuid: string): string {
  const a = accountBy(uuid);
  if (!a) return page(`<div class="topbar">${backBtn("akun")}<span class="title">Chat</span></div>
    ${emptyHtml("message", "Akun tidak ditemukan", "Akun ini mungkin sudah dihapus.")}`);
  const msgs = directMsgs(uuid); const st = statusOf(a);
  return `<main class="chat-page">
    <div class="chat-head">${backBtn(`detail:${uuid}`)}${avatarHtml(a, "sm")}
      <div class="grow"><b class="ellipsis" style="display:block">${esc(a.alias)}</b>
      <span class="muted small">${esc([a.role, st.label].filter(Boolean).join(" · "))}</span></div></div>
    ${online ? "" : `<div style="padding:0 16px">${offlineBanner()}</div>`}
    <div class="chat-scroll" id="chat-scroll">
      ${msgs.length ? msgsHtml(msgs, { group: false, retryAct: "retry-direct", retryArg: uuid })
        : emptyHtml("message", "Belum ada pesan", `Mulai obrolan dengan ${a.alias}.`)}
    </div>
    ${composerHtml(`pribadi:${uuid}`, "Tulis pesan", "kirim-direct", uuid)}
  </main>`;
}

function chatGrupHtml(id: string): string {
  const g = groups().find((x) => x.id === id);
  if (!g) return page(`<div class="topbar">${backBtn("grup")}<span class="title">Grup</span></div>
    ${emptyHtml("users", "Grup tidak ditemukan", "Grup ini mungkin sudah dihapus.")}`);
  const members = g.members.map((m) => accountBy(m.uuid)).filter(Boolean) as Account[];
  const target = mentionTarget.get(id) ?? null;
  const modeLabel = g.workflowMode === "commander" ? "Komandan"
    : g.workflowMode === "a2a_relay" ? "Estafet" : "Diskusi paralel";
  return `<main class="chat-page">
    <div class="chat-head">${backBtn("grup")}
      <span class="stack-avatars">${members.slice(0, 3).map((a) => avatarHtml(a, "sm")).join("")}</span>
      <div class="grow"><b class="ellipsis" style="display:block">${esc(g.name)}</b>
      <span class="muted small">${members.length} anggota · ${esc(modeLabel)}</span></div>
      <button class="icon-btn plain" data-act="menu-grup" data-arg="${esc(id)}" aria-label="Menu grup">${ico("dots")}</button></div>
    ${online ? "" : `<div style="padding:0 16px">${offlineBanner()}</div>`}
    ${members.length === 0
      ? `<div style="padding:16px">${emptyHtml("users", "Grup tanpa anggota",
          "Grup ini tidak punya anggota, jadi pesan tidak bisa dikirim. Buat grup baru dengan anggota.")}</div>`
      : `<div class="chips" style="padding:0 16px;margin:4px 0 8px">
          <button class="chip ${target === null ? "on" : ""}" data-act="mention-chip"
            data-arg="${esc(id)}" data-uuid="" aria-pressed="${target === null}">Semua</button>
          ${members.map((a) => `<button class="chip ${target === a.uuid ? "on" : ""}"
            data-act="mention-chip" data-arg="${esc(id)}" data-uuid="${esc(a.uuid)}"
            aria-pressed="${target === a.uuid}">@${esc(label(a))}</button>`).join("")}
        </div>
        <div class="chat-scroll" id="chat-scroll">
          ${g.messages.length ? msgsHtml(g.messages, { group: true, retryAct: "retry-grup", retryArg: id })
            : emptyHtml("message", "Belum ada pesan", "Kirim pesan pertama ke grup ini.")}
        </div>
        ${composerHtml(`grup:${id}`, "Ketik @ untuk sebut anggota…", "kirim-grup", id)}`}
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
const GRUP_MODES = [
  { id: "parallel", label: "Diskusi paralel", desc: "Semua anggota menjawab bersamaan." },
  { id: "a2a_relay", label: "Estafet", desc: "Anggota menjawab bergantian, meneruskan ke berikutnya." },
  { id: "commander", label: "Komandan", desc: "Anggota pertama terpilih memimpin dan membagi tugas." },
];
function buatGrupHtml(): string {
  if (accounts().length === 0) return page(`
    <div class="topbar">${backBtn("grup")}<span class="title">Buat grup</span></div>
    ${emptyHtml("user", "Belum ada akun", "Grup butuh anggota. Tambahkan akun Muse dulu.",
      `<p style="margin-top:14px"><button class="btn" data-act="nav" data-arg="tambahAkun">${ico("plus")} Tambah akun</button></p>`)}`);
  return page(`
    <div class="topbar">${backBtn("grup")}<span class="title">Buat grup</span></div>
    <div class="field"><label for="g-nama">Nama grup</label>
      <input id="g-nama" type="text" data-keep="grup-nama" value="${esc(drafts.get("grup-nama") ?? "")}"
        placeholder="mis. Tim Riset" maxlength="60" autocomplete="off" /></div>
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
    <button class="btn block" data-act="simpan-grup" ${busy ? "disabled" : ""}>
      ${busy ? esc(busy) : "Buat grup"}</button>`);
}

/* ---------- Tugas ---------- */
const TASK_STATUS: Record<string, { label: string; cls: string }> = {
  todo: { label: "Belum mulai", cls: "" },
  in_progress: { label: "Sedang dikerjakan", cls: "warn" },
  blocked: { label: "Terhambat", cls: "err" },
  done: { label: "Selesai", cls: "ok" },
};
function tugasHtml(): string {
  const all = groups().flatMap((g) => (g.taskCards ?? []).map((t) => ({ t, grup: g })))
    .sort((x, y) => (y.t.updatedAtMs ?? 0) - (x.t.updatedAtMs ?? 0));
  const list = all.filter(({ t }) => tugasTab === "selesai" ? t.status === "done" : t.status !== "done");
  return page(`
    <h1>Tugas</h1><p class="sub">Kartu tugas dari semua grup.</p>
    <div class="chips">
      <button class="chip ${tugasTab === "aktif" ? "on" : ""}" data-act="tugas-tab" data-arg="aktif"
        aria-pressed="${tugasTab === "aktif"}">Aktif</button>
      <button class="chip ${tugasTab === "selesai" ? "on" : ""}" data-act="tugas-tab" data-arg="selesai"
        aria-pressed="${tugasTab === "selesai"}">Selesai</button></div>
    ${list.length === 0
      ? emptyHtml("list", tugasTab === "aktif" ? "Tidak ada tugas aktif" : "Belum ada tugas selesai",
          tugasTab === "aktif" ? "Tugas dari grup akan muncul di sini." : "Tugas yang selesai akan muncul di sini.")
      : `<div class="stack">${list.map(({ t, grup }) => {
          const st = TASK_STATUS[t.status] ?? TASK_STATUS.todo;
          return `<button class="list-item" data-act="chat-grup" data-arg="${esc(grup.id)}">
            <span class="grow"><span class="name" style="display:block">${esc(t.title)}</span>
            <span class="muted small" style="display:block">${esc(
              [grup.name, t.currentOwnerName, t.stepLabel].filter(Boolean).join(" · "))}</span>
            <span class="muted small">${esc(fmtDate(t.updatedAtMs))}</span></span>
            <span class="badge ${st.cls}">${esc(st.label)}</span></button>`;
        }).join("")}</div>`}`, "tugas");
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
        <span class="muted small">Beri tahu saat ada balasan</span></span>
        ${switchHtml(notif, "toggle-notif", "Notifikasi balasan")}</div>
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
      ${menuRow("shield", "Privasi dan keamanan", "Data tersimpan terenkripsi di HP ini", "nav", "keamanan")}
    </div>
    <div class="menu-group">
      ${menuRow("info", "Tentang aplikasi", "Versi 0.9.25", "nav", "tentang")}
    </div>
    <p class="muted small" style="padding:0 4px">Sesi login dan riwayat tetap tersimpan terenkripsi
      di HP ini, baik kunci aplikasi aktif maupun tidak. Kunci aplikasi hanya menambah lapisan
      PIN/sidik jari saat membuka Muse Hub.</p>
    </div>`, "pengaturan");
}

function keamananHtml(): string {
  const notifPerm = "Notification" in window ? Notification.permission : "default";
  const notifStatus = notifPerm === "granted" ? "Diizinkan"
    : notifPerm === "denied" ? "Ditolak di pengaturan HP" : "Diminta saat dipakai";
  const row = (icon: IconName, name: string, sub: string, status: string): string =>
    `<div class="menu-row"><span class="menu-ico" aria-hidden="true">${ico(icon)}</span>
      <span class="grow"><span class="name" style="display:block">${esc(name)}</span>
      <span class="muted small">${esc(sub)}</span></span>
      <span class="badge">${esc(status)}</span></div>`;
  return page(`
    <div class="topbar">${backBtn("pengaturan")}<span class="title">Privasi dan keamanan</span></div>
    <section class="hero-card" style="margin-top:0">
      <div style="font-size:22px;font-weight:750">Datamu tetap di HP ini</div>
      <p class="lbl" style="margin-top:8px;line-height:1.55">Sesi login dan riwayat tersimpan
        terenkripsi di HP ini. Pesan yang kamu kirim diteruskan ke Muse.</p>
    </section>
    <h2>Yang tidak ada di Muse Hub</h2>
    <div class="menu-group">
      ${row("chart", "Telemetri", "Tidak ada pelacakan pemakaian", "Tidak ada")}
      ${row("cloud", "Sinkronisasi cloud penulis", "Data tidak disalin ke server penulis", "Tidak ada")}
      ${row("monitor", "Remote control", "Tidak ada akses jarak jauh ke HP ini", "Tidak ada")}
    </div>
    <h2>Izin aplikasi</h2>
    <div class="menu-group">
      ${row("globe", "Internet", "Untuk meneruskan pesan ke Muse", online ? "Terhubung" : "Tidak terhubung")}
      ${row("camera", "Kamera & mikrofon", "Hanya saat kamu melampirkan foto", "Diminta saat dipakai")}
      ${row("bell", "Notifikasi", "Beri tahu saat ada balasan", notifStatus)}
      ${row("fingerprint", "Sidik jari / wajah", "Untuk membuka kunci aplikasi",
        lock?.biometricStatus === "available" ? "Tersedia" : "Tidak tersedia")}
    </div>`);
}
function tentangHtml(): string {
  return page(`
    <div class="topbar">${backBtn("pengaturan")}<span class="title">Tentang aplikasi</span></div>
    <div class="card" style="text-align:center;padding:28px 18px">
      <div style="background:var(--navy);border-radius:20px;padding:20px 0 14px;margin-bottom:16px">${logoHtml("sm")}</div>
      <div style="font-size:22px;font-weight:750">Muse Hub</div>
      <p class="sub">Versi 0.9.25</p>
      <p class="sub" style="margin-top:12px;line-height:1.55">Semua akun Muse kamu dalam satu
        tempat, dengan sesi dan riwayat terenkripsi di HP ini.</p>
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
    body = `<h2>Lampirkan</h2><p class="sub">Maksimal 20 MB per berkas.</p>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="kamera">${ico("camera")} Kamera</button>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="gambar">${ico("image")} Gambar</button>
      <button class="sheet-opt" data-act="lampiran-pilih" data-arg="file">${ico("file")} File</button>
      <button class="sheet-opt" data-act="tutup-sheet" style="justify-content:center">Batal</button>
      <input type="file" id="file-lampiran" hidden aria-hidden="true" />`;
  } else if (sheet.kind === "konfirmasi") {
    body = `<h2>${esc(sheet.judul)}</h2><p class="sub" style="line-height:1.55">${esc(sheet.isi)}</p>
      <button class="btn danger block" style="margin-top:18px" data-act="konfirmasi-ya" ${busy ? "disabled" : ""}>
        ${busy ? esc(busy) : esc(sheet.tombol)}</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "namaPengguna") {
    body = `<h2>Nama pengguna</h2>
      <p class="sub">Dipakai untuk sapaan di Beranda. Kosongkan untuk sapaan generik.</p>
      <div class="field" style="margin-top:16px"><label for="s-nama">Nama</label>
        <input id="s-nama" type="text" autocomplete="name" maxlength="40"
          placeholder="Nama kamu" value="${esc(userName())}" /></div>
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
        <input id="s-pin" type="password" inputmode="numeric" autocomplete="off" maxlength="12" /></div>
      <div class="field"><label for="s-pin2">Ulangi PIN</label>
        <input id="s-pin2" type="password" inputmode="numeric" autocomplete="off" maxlength="12" /></div>
      ${bio ? `<label class="row" style="margin-bottom:16px;cursor:pointer">
        <input type="checkbox" id="s-bio" checked style="width:22px;height:22px" />
        <span>Izinkan sidik jari/wajah untuk membuka</span></label>` : ""}
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="simpan-pin" ${busy ? "disabled" : ""}>
        ${busy ? esc(busy) : "Aktifkan kunci"}</button>
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "matikanKunci") {
    const bio = lock?.biometricEnabled && lock?.biometricStatus === "available";
    body = `<h2>Matikan kunci aplikasi</h2>
      <p class="sub">Verifikasi dulu dengan PIN${bio ? " atau sidik jari/wajah" : ""}.
        Data tetap tersimpan terenkripsi di HP ini.</p>
      <div class="field" style="margin-top:16px"><label for="s-pin">PIN aplikasi</label>
        <input id="s-pin" type="password" inputmode="numeric" autocomplete="off" maxlength="12" /></div>
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="matikan-pin" ${busy ? "disabled" : ""}>
        ${busy ? esc(busy) : "Matikan kunci"}</button>
      ${bio ? `<button class="btn soft block" style="margin-top:10px" data-act="matikan-bio"
        ${busy ? "disabled" : ""}>Pakai sidik jari atau wajah</button>` : ""}
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  } else if (sheet.kind === "backup") {
    body = `<h2>Backup terenkripsi</h2>
      <p class="sub" style="line-height:1.55">Backup berisi data akun, grup, dan riwayat —
        <b>tidak</b> berisi sesi login. Setelah dipulihkan kamu tetap perlu login ulang
        tiap akun.</p>
      <div class="field" style="margin-top:16px"><label for="s-pass">Kata sandi backup (min. 8 karakter)</label>
        <input id="s-pass" type="password" autocomplete="new-password" /></div>
      <div class="field"><label for="s-pass2">Ulangi kata sandi</label>
        <input id="s-pass2" type="password" autocomplete="new-password" /></div>
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      <button class="btn block" data-act="simpan-backup" ${busy ? "disabled" : ""}>
        ${busy ? esc(busy) : "Buat backup"}</button>
      <button class="btn soft block" style="margin-top:10px" data-act="buka-pulihkan"
        ${busy ? "disabled" : ""}>Pulihkan dari backup</button>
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
        <input id="s-pass" type="password" autocomplete="current-password" /></div>
      ${pv ? `<div class="card" style="margin-bottom:16px"><b>Isi backup</b>
        <p class="sub" style="margin-top:6px">${pv.accounts} akun \u00b7 ${pv.groups} grup \u00b7
        ${pv.directChats} chat pribadi${pv.exportedAtMs
          ? ` \u00b7 dibuat ${esc(fmtDate(pv.exportedAtMs))}` : ""}</p>
        <p class="sub small" style="margin-top:6px">Gabung: data backup ditambahkan,
        yang sama tidak diduplikat. Timpa: data lokal diganti isi backup.</p></div>` : ""}
      ${sheetError ? `<div class="banner err" role="alert">${esc(sheetError)}</div>` : ""}
      ${pv
        ? `<button class="btn block" data-act="pulihkan-gabung" ${busy ? "disabled" : ""}>
             ${busy ? esc(busy) : "Gabung dengan data lokal"}</button>
           <button class="btn danger block" style="margin-top:10px" data-act="pulihkan-timpa"
             ${busy ? "disabled" : ""}>Timpa data lokal</button>`
        : `<button class="btn block" data-act="pratinjau-backup" ${busy ? "disabled" : ""}>
             ${busy ? esc(busy) : "Periksa backup"}</button>`}
      <button class="btn ghost block" style="margin-top:10px" data-act="tutup-sheet">Batal</button>`;
  }
  return `<div class="overlay" data-act="overlay"><div class="sheet" role="dialog" aria-modal="true">
    <div class="grab" aria-hidden="true"></div>${body}</div></div>`;
}

/* ---------- render (jaga isi input + fokus + scroll chat) ---------- */
let lastScreenKey = "";
function render(): void {
  const screenKey = JSON.stringify(screen);
  document.body.classList.toggle("same-screen", screenKey === lastScreenKey);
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
    case "keamanan": html = keamananHtml(); break;
    case "tentang": html = tentangHtml(); break;
  }
  app.innerHTML = html + sheetHtml() +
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
  if (cs && wasBottom) cs.scrollTop = cs.scrollHeight;
}

/* ---------- snapshot masuk ---------- */
function applySnapshot(next: Snapshot): void {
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
}
async function refresh(): Promise<void> {
  applySnapshot(await invoke<Snapshot>("get_manager_state"));
}

/* ---------- berkas: gambar profil + lampiran ---------- */
function resizeImage(file: File): Promise<string> {
  return new Promise((res, rej) => {
    const url = URL.createObjectURL(file);
    const img = new Image();
    img.onload = () => {
      URL.revokeObjectURL(url);
      const scale = Math.min(1, 512 / Math.max(img.width, img.height));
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
function fileToAttachment(file: File): Promise<Attachment> {
  return new Promise((res, rej) => {
    const r = new FileReader();
    r.onload = () => res({
      name: file.name, mimeType: file.type || "application/octet-stream",
      dataBase64: String(r.result).split(",")[1] ?? "", size: file.size,
    });
    r.onerror = () => rej(new Error("berkas"));
    r.readAsDataURL(file);
  });
}
let pendingImageKind: "avatar" | "latar" = "avatar";
let pendingAttachKey = "";
document.addEventListener("change", (e) => {
  const input = e.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  if (input.id === "file-gambar") {
    void resizeImage(file).then((dataUrl) => {
      if (pendingImageKind === "avatar") formAvatar = dataUrl; else formBg = dataUrl;
      render();
    }).catch(() => toast("Gambar tidak bisa dibaca. Coba gambar lain."));
  } else if (input.id === "file-backup") {
    if (file.size > 25 * 1024 * 1024) { toast("Berkas backup lebih dari 25 MB."); return; }
    void file.text().then((text) => {
      restoreContent = text; restoreFileName = file.name; restorePreview = null;
      sheetError = ""; render();
    }).catch(() => toast("Berkas backup tidak bisa dibaca."));
  } else if (input.id === "file-lampiran") {
    if (file.size > 20 * 1024 * 1024) { toast("Berkas lebih dari 20 MB, tidak bisa dilampirkan."); return; }
    void fileToAttachment(file).then((att) => {
      const list = attachMap.get(pendingAttachKey) ?? [];
      list.push(att); attachMap.set(pendingAttachKey, list);
      sheet = null; render();
    }).catch(() => toast("Berkas tidak bisa dibaca. Coba berkas lain."));
  }
});

/* ---------- aksi ---------- */
function go(s: Screen): void { screen = s; mentionOpenFor = ""; render(); window.scrollTo(0, 0); }
function navTo(arg: string): void {
  if (arg.startsWith("detail:")) return go({ name: "detailAkun", uuid: arg.slice(7) });
  if (arg === "tambahAkun") {
    formAvatar = ""; formBg = ""; formColor = AVATAR_COLORS[0];
    drafts.delete("profil-nama"); drafts.delete("profil-role");
  }
  if (arg === "buatGrup") { grupSelected = new Set(); grupMode = "parallel"; drafts.delete("grup-nama"); }
  go({ name: arg } as Screen);
}
const inputVal = (id: string): string =>
  document.querySelector<HTMLInputElement>(`#${id}`)?.value ?? "";

async function sendChat(kind: "direct" | "grup", id: string): Promise<void> {
  const chatKey = kind === "direct" ? `pribadi:${id}` : `grup:${id}`;
  if (busy) return;
  const text = (drafts.get(`chat:${chatKey}`) ?? "").trim();
  const atts = attachMap.get(chatKey) ?? [];
  if (!text && atts.length === 0) return;
  const content = text || atts.map((f) => f.name).join(", ");
  const result = await run("Mengirim…", async () => {
    if (kind === "direct") {
      return invoke<Snapshot>("send_direct_message",
        { providerId: "muse", uuid: id, content, attachments: atts });
    }
    const target = mentionTarget.get(id) ?? null;
    let sub = submissionIds.get(chatKey);
    if (!sub || sub.content !== content) {
      sub = { content, id: crypto.randomUUID() };
      submissionIds.set(chatKey, sub);
    }
    return invoke<Snapshot>("send_group_message", {
      groupId: id, content,
      targetMembers: target ? [{ providerId: "muse", uuid: target }] : null,
      autoChannels: null, attachments: atts, replyToId: null, templateId: null,
      clientMsgId: sub.id,
    });
  });
  if (result) {
    // Kirim diterima backend: composer dibersihkan. DOM textarea juga
    // dikosongkan agar render() tidak menghidupkan draft lama dari
    // elemen [data-keep] yang masih berisi teks terkirim.
    drafts.set(`chat:${chatKey}`, "");
    const ta = app.querySelector<HTMLTextAreaElement>(
      `[data-keep="chat:${CSS.escape(chatKey)}"]`);
    if (ta) ta.value = "";
    attachMap.delete(chatKey); mentionOpenFor = ""; submissionIds.delete(chatKey);
    applySnapshot(result);
  }
}

document.addEventListener("click", (e) => {
  const el = (e.target as HTMLElement).closest<HTMLElement>("[data-act]");
  if (!el) return;
  const act = el.dataset.act!; const arg = el.dataset.arg ?? "";
  if (act === "overlay") { if (e.target === el) { sheet = null; sheetError = ""; render(); } return; }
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
  if (keep.startsWith("chat:grup:") && el.value.endsWith("@")) {
    mentionOpenFor = keep.slice(5); render();
  } else if (mentionOpenFor && keep === `chat:${mentionOpenFor}` && !el.value.includes("@")) {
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
    case "tugas-tab": tugasTab = arg as typeof tugasTab; render(); return;
    case "sync-kuota": {
      busy = "Menyinkronkan kuota…"; render();
      try {
        const r = await withTimeout(
          invoke<{ snapshot: Snapshot; attempted: number; succeeded: number }>(
            "trigger_quota_sync"), 60_000);
        applySnapshot(r.snapshot);
        toast(quotaSyncMessage(r.attempted, r.succeeded));
      } catch (e) {
        // Gagal/kosong/timeout: data terakhir tetap tampil apa adanya.
        toast(errText(e));
      } finally { busy = ""; render(); }
      return;
    }
    /* --- PIN terkunci --- */
    case "pin-key":
      if (arg === "hapus") pinEntry = pinEntry.slice(0, -1);
      else if (pinEntry.length < 12) pinEntry += arg;
      lockMsg = ""; render(); return;
    case "pin-buka": {
      const pin = pinEntry;
      busy = "Membuka…"; render();
      try {
        lock = await invoke<LockState>("unlock_with_pin", { pin });
        pinEntry = ""; lockMsg = ""; await afterUnlock();
      } catch (err) {
        pinEntry = "";
        const code = errorCode(err);
        if (code === "MH-LOCK-03") {
          lock = await invoke<LockState>("get_lock_state").catch(() => lock);
          startCountdown(lock?.retryAfterSecs ?? 30);
        }
        lockMsg = errText(err);
        lockShake = true; window.setTimeout(() => { lockShake = false; }, 400);
      } finally { busy = ""; render(); }
      return;
    }
    case "pin-bio": {
      busy = "Memverifikasi…"; render();
      try {
        lock = await invoke<LockState>("unlock_with_biometric");
        pinEntry = ""; lockMsg = ""; await afterUnlock();
      } catch (err) { lockMsg = errText(err); }
      finally { busy = ""; render(); }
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
          avatarColor: formColor,
          profileAvatarUrl: formAvatar || null, backgroundUrl: formBg || null,
        }));
      if (updated) applySnapshot(updated);
      pendingLoginUuid = baru.uuid;
      const switched = await run("Membuka login Muse…", () =>
        invoke<Snapshot>("switch_account", { providerId: "muse", uuid: baru.uuid }));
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
        invoke<Snapshot>("switch_account", { providerId: "muse", uuid: arg }));
      if (r) { applySnapshot(r); toast("Selesaikan login Muse di jendela yang terbuka."); }
      else toast("Login gagal dibuka. Periksa koneksi lalu coba lagi.");
      return;
    }
    case "logout-akun": {
      const a = accountBy(arg);
      sheet = { kind: "konfirmasi", judul: "Logout akun ini?",
        isi: `Sesi login ${a?.alias ?? "akun ini"} akan dihapus dari HP ini. Akun dan riwayatnya tetap ada, kamu bisa login lagi nanti.`,
        tombol: "Logout",
        aksi: () => void (async () => {
          const r = await run("Logout…", () => invoke<Snapshot>("clear_account_data",
            { providerId: "muse", uuid: arg, force: true }));
          sheet = null;
          if (r) { applySnapshot(r); toast("Sudah logout."); }
          render();
        })() };
      render(); return;
    }
    case "hapus-akun": {
      const a = accountBy(arg);
      sheet = { kind: "konfirmasi", judul: "Hapus akun ini?",
        isi: `${a?.alias ?? "Akun ini"} beserta sesi dan riwayat chat pribadinya akan dihapus dari HP ini. Tindakan ini tidak bisa dibatalkan.`,
        tombol: "Hapus akun",
        aksi: () => void (async () => {
          const r = await run("Menghapus…", () => invoke<Snapshot>("remove_account",
            { providerId: "muse", uuid: arg }));
          sheet = null;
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
        { providerId: "muse", uuid: arg, msgId: el.dataset.msg }));
      if (r) applySnapshot(r); return;
    }
    case "retry-grup": {
      const r = await run("Mencoba lagi…", () => invoke<Snapshot>("retry_group_message",
        { groupId: arg, msgId: el.dataset.msg, resumeCommander: false, forceRetry: false }));
      if (r) applySnapshot(r); return;
    }
    case "mention-chip":
      mentionTarget.set(arg, el.dataset.uuid || null); render(); return;
    case "mention-pilih": {
      const chatKey = arg; const grupId = chatKey.slice(5);
      const uuid = el.dataset.uuid ?? "";
      mentionTarget.set(grupId, uuid || null);
      const key = `chat:${chatKey}`;
      const draft = drafts.get(key) ?? "";
      const nama = uuid ? (accountBy(uuid) ? label(accountBy(uuid)!) : "") : "Semua";
      drafts.set(key, draft.replace(/@[^@\s]*$/, `@${nama} `));
      mentionOpenFor = ""; render(); return;
    }
    case "menu-grup": {
      const g = groups().find((x) => x.id === arg);
      sheet = { kind: "konfirmasi", judul: `Hapus grup “${g?.name ?? ""}”?`,
        isi: "Grup beserta seluruh riwayat pesannya akan dihapus dari HP ini. Tindakan ini tidak bisa dibatalkan.",
        tombol: "Hapus grup",
        aksi: () => void (async () => {
          const r = await run("Menghapus grup…", () =>
            invoke<Snapshot>("delete_group_chat", { groupId: arg }));
          sheet = null;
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
            groupId: baru.id, workflowMode: grupMode, maxRelayHops: 8,
            commander: grupMode === "commander" ? members[0] : null,
            crossMemberContext: true, allowRelayReturn: true, maxRevisitsPerMember: 2,
          }));
        if (r) applySnapshot(r);
        toast("Grup dibuat."); go({ name: "chatGrup", id: baru.id });
      } else go({ name: "grup" });
      return;
    }
    /* --- pengaturan --- */
    case "buka-nama": sheet = { kind: "namaPengguna" }; render(); return;
    case "simpan-nama": {
      const nama = inputVal("s-nama").trim().replace(/\s+/g, " ").slice(0, 40);
      if (nama) localStorage.setItem("mh-nama-pengguna", nama);
      else localStorage.removeItem("mh-nama-pengguna");
      sheet = null; toast(nama ? "Nama pengguna disimpan." : "Sapaan generik dipakai."); render(); return;
    }
    case "buka-tema": sheet = { kind: "tema" }; render(); return;
    case "pilih-tema":
      localStorage.setItem("mh-tema", arg); applyTheme(); sheet = null; render(); return;
    case "toggle-notif": {
      const next = !(snap?.settings?.replyNotificationEnabled ?? true);
      const r = await run("Menyimpan…", () => invoke<Snapshot>("update_app_settings", {
        minimizeToTray: true, globalShortcut: "",
        replyNotificationEnabled: next,
        replySoundEnabled: snap?.settings?.replySoundEnabled ?? true,
      }));
      if (r) applySnapshot(r); return;
    }
    case "toggle-kunci":
      sheet = lock?.pinSet ? { kind: "matikanKunci" } : { kind: "buatPin" };
      sheetError = ""; render(); return;
    case "simpan-pin": {
      const pin = inputVal("s-pin"); const pin2 = inputVal("s-pin2");
      if (!/^\d{4,12}$/.test(pin)) { sheetError = "PIN harus 4–12 angka."; render(); return; }
      if (pin !== pin2) { sheetError = errText(new Error("MH-LOCK-07")); render(); return; }
      const bio = document.querySelector<HTMLInputElement>("#s-bio")?.checked ?? false;
      const r = await run("Mengaktifkan kunci…", () =>
        invoke<LockState>("set_app_pin", { pin, biometricEnabled: bio }));
      if (r) { lock = r; sheet = null; toast("Kunci aplikasi aktif."); render(); }
      return;
    }
    case "matikan-pin": {
      const pin = inputVal("s-pin");
      if (!pin) { sheetError = "Masukkan PIN untuk verifikasi."; render(); return; }
      try {
        lock = await invoke<LockState>("disable_app_lock", { pin });
        sheet = null; toast("Kunci aplikasi dimatikan. Data tetap terenkripsi."); render();
      } catch (err) { sheetError = errText(err); render(); }
      return;
    }
    case "matikan-bio": {
      try {
        lock = await invoke<LockState>("disable_app_lock_biometric");
        sheet = null; toast("Kunci aplikasi dimatikan. Data tetap terenkripsi."); render();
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
      if (r) { lock = r; pinEntry = ""; lockMsg = ""; go({ name: "terkunci" }); }
      return;
    }
    case "buka-backup": sheet = { kind: "backup" }; sheetError = ""; render(); return;
    case "buka-pulihkan":
      sheet = { kind: "pulihkan" }; sheetError = "";
      restoreContent = ""; restoreFileName = ""; restorePreview = null; render(); return;
    case "pilih-backup":
      document.querySelector<HTMLInputElement>("#file-backup")?.click(); return;
    case "pratinjau-backup": {
      const pass = inputVal("s-pass");
      if (!restoreContent) { sheetError = "Pilih berkas backup dulu."; render(); return; }
      if (!pass) { sheetError = "Masukkan kata sandi backup."; render(); return; }
      try {
        restorePreview = await invoke("preview_encrypted_backup",
          { content: restoreContent, password: pass });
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
          { content: restoreContent, password: pass, mode }));
      if (r) {
        sheet = null; restoreContent = ""; restorePreview = null;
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
        invoke<{ filename: string; savedPath: string }>("export_encrypted_backup", { password: pass }));
      if (r) { sheet = null; toast(`Backup tersimpan: ${r.filename}`); render(); }
      return;
    }
    case "konfirmasi-ya":
      if (sheet?.kind === "konfirmasi") sheet.aksi(); return;
    case "tutup-sheet": sheet = null; sheetError = ""; render(); return;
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
async function afterUnlock(): Promise<void> {
  try {
    await refresh();
    go(localStorage.getItem("mh-pernah-mulai") ? { name: "beranda" } : { name: "mulai" });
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
void listen<Snapshot>("manager-state-changed", (e) => {
  if (screen.name !== "terkunci" && screen.name !== "boot") applySnapshot(e.payload);
}).catch(() => undefined);
applyTheme();
void boot();
