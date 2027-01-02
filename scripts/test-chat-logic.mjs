import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  accountLabel, errorCode, errorText, quotaSyncMessage, quotaErrorLabel, greeting,
  clampPercent, quotaSummary, tickState, workingLabel, roundProgress,
  ALL_TARGET, AUTO_TARGET, groupTargetPayload, workflowLabel, attachmentError,
  modeHint, findKnownMention, stripKnownMentions, isNewerSnapshot,
  applyGroupMessagePatch, applyStreamText, mergePatchedMessages,
  isSuperseded, senderUuidOf, submissionFingerprint, drainQueueLoop,
  quotaAgeLabel, quotaFreshness, quotaSyncTimeoutMs,
  TERMINAL_STATUSES, hasCjk, cleanSystemLabel, sanitizeNotice,
  safeBackgroundUrl, isUnknownProven, dropFirstFingerprint,
  queuedSendStaleReason, imageTooLarge, quotaNeedsSync,
  parseMuseOptions, renderMarkdown, stripMarkdown, escapeHtml, berandaSummary,
  parseGithubRepo, activityClass,
  computerKindLabel, computerDetailError, computerStatusLabel,
  bridgeStatusLabel, remoteStatusLabel, normalizeBackupJadwal,
  backupJadwalLabel, secTimeLabel, appendTranscript, speechErrorLabel,
  matchQuery, filterAccounts, sortNotes, filterNotes, noteError,
  NOTE_MAX_COUNT, NOTE_MAX_TITLE, NOTE_MAX_BODY,
  filterPalette, paletteNextIndex, backupDue, backupAutoLabel,
  secEpochMs, expiryLabel, extensionConnLabel, pairingCodeError,
  normalizePairingRequests, normalizeRemoteSessions, normalizePairingCode,
  groupMemberEligible, GROUP_MODE_DESC, loginViewBarVisible,
} from "../src/chat_logic.ts";
import { SKILL_CATALOG, SKILL_CATEGORIES, SKILL_CATALOG_DATE,
  skillInstallMessage, skillRemoveMessage } from "../src/skill_catalog.ts";

// Nama mention/pengirim utuh, bukan fragmen "p".
assert.equal(accountLabel("coding"), "coding");
assert.equal(accountLabel("p", "coding"), "coding");
assert.equal(accountLabel("p", null, "coding@example.com"), "coding");
assert.equal(accountLabel("p"), "p");

// Kode error spesifik tersanitasi, bukan MH-UMUM-01 untuk semua.
assert.equal(errorCode("MH-TIMEOUT-01"), "MH-TIMEOUT-01");
assert.equal(errorCode("Muse 服务端暂未生成可同步的回复内容"), "MH-BALAS-01");
assert.equal(errorCode("缺少 Muse 登录 Cookie"), "MH-SESI-01");
assert.equal(errorCode("等待回复超时"), "MH-TIMEOUT-01");
assert.equal(errorCode("已手动停止接力"), "MH-STOP-01");
assert.equal(errorCode("apa pun", true), "MH-PARSIAL-01");
assert.equal(errorCode("apa pun"), "MH-KIRIM-01");
assert.match(errorText("MH-BALAS-01"), /menyinkronkan/);
assert.match(errorText("MH-STOP-01"), /Dihentikan/);

// Sinkron kuota: sukses/sebagian/gagal/kosong tidak kontradiktif.
// (0,0) = tidak ada akun dicoba -> MH-KUOTA-02, bukan kegagalan.
assert.equal(quotaSyncMessage(1, 1), "Kuota disinkronkan.");
assert.match(quotaSyncMessage(2, 1), /sebagian/);
assert.match(quotaSyncMessage(1, 0), /MH-KUOTA-01/);
assert.match(quotaSyncMessage(0, 0), /MH-KUOTA-02/);

// Rata-rata kuota: hanya akun berdata, persen di-clamp 0-100.
assert.deepEqual(quotaSummary([80, null, 40, undefined]),
  { avg: 60, counted: 2, total: 4 });
assert.deepEqual(quotaSummary([150, -20]), { avg: 50, counted: 2, total: 2 });
assert.deepEqual(quotaSummary([null]), { avg: null, counted: 0, total: 1 });
assert.equal(clampPercent(120.6), 100);
assert.equal(clampPercent(-3), 0);

// Sapaan generik, nama hanya bila diatur pengguna.
assert.equal(greeting(), "Halo");
assert.equal(greeting("  "), "Halo");
assert.equal(greeting("  Budi  Santoso "), "Halo, Budi Santoso");

// Centang agregat: bekerja > gagal > terkirim; tidak pernah "dibaca".
assert.equal(tickState("done", []), "sent");
assert.equal(tickState("done", ["done", "done"]), "sent");
assert.equal(tickState("done", ["done", "streaming"]), "working");
assert.equal(tickState("done", ["queued"]), "working");
assert.equal(tickState("done", ["done", "error"]), "failed");
assert.equal(tickState("done", ["needs_auth"]), "failed");
assert.equal(tickState("done", ["error", "waiting_approval"]), "working");
assert.equal(tickState("sending", []), "working");
assert.equal(tickState("error", ["done"]), "failed");

// Label bekerja: status + stageLabel diterjemahkan, tanpa Mandarin.
assert.equal(workingLabel("queued"), "Menunggu giliran…");
assert.equal(workingLabel("waiting_approval"), "Menunggu persetujuan…");
assert.equal(workingLabel("streaming"), "Menyiapkan balasan…");
assert.equal(workingLabel("sending"), "Sedang berpikir…");
assert.equal(workingLabel("streaming", "交叉评审"), "Meninjau draf…");
assert.equal(workingLabel("streaming", "方案初稿"), "Menyiapkan draf awal…");
assert.equal(workingLabel("streaming", "综合定稿"), "Menyusun hasil akhir…");
assert.equal(workingLabel("streaming", "tahap-asing"), "Menyiapkan balasan…");

// Progres ronde: hanya balasan setelah pesan user terakhir.
assert.deepEqual(roundProgress([
  { role: "user", status: "done" }, { role: "assistant", status: "done" },
  { role: "user", status: "done" },
  { role: "assistant", status: "done" },
  { role: "assistant", status: "streaming" },
  { role: "assistant", status: "error" },
]), { working: 1, done: 1, failed: 1, total: 3 });
assert.deepEqual(roundProgress([]),
  { working: 0, done: 0, failed: 0, total: 0 });

// Target grup: Semua eksplisit / Otomatis null / akun tertentu.
assert.deepEqual(groupTargetPayload(ALL_TARGET, ["u1", "u2"]), {
  targetMembers: [{ providerId: "muse", uuid: "u1" },
    { providerId: "muse", uuid: "u2" }],
  autoChannels: null,
});
assert.deepEqual(groupTargetPayload(AUTO_TARGET, ["u1", "u2"]),
  { targetMembers: null, autoChannels: ["muse"] });
assert.deepEqual(groupTargetPayload("u2", ["u1", "u2"]), {
  targetMembers: [{ providerId: "muse", uuid: "u2" }], autoChannels: null,
});
assert.equal(workflowLabel("review"), "Review");
assert.equal(workflowLabel("parallel"), "Diskusi paralel");

// Label mode jujur per kombinasi mode+target.
assert.match(modeHint("commander", ALL_TARGET, 3), /Pemimpin bagi tugas.*Pekerja: anggota terpilih/);
assert.match(modeHint("commander", AUTO_TARGET, 3), /Satu pekerja dipilihkan otomatis/);
assert.match(modeHint("commander", ALL_TARGET, 1), /Butuh minimal 1 pekerja/);
assert.match(modeHint("a2a_relay", ALL_TARGET, 3), /Bergiliran nyambungin.*semua anggota terpilih/);
assert.match(modeHint("review", "u1", 3), /Minimal 2 peserta/);
assert.match(modeHint("review", ALL_TARGET, 2), /hasil akhir/);

// Mention dikenal di teks vs chip; kode/kutipan diabaikan.
assert.equal(findKnownMention("halo @Nara, cek ini", ["Nara"]), "@Nara");
assert.equal(findKnownMention("@Semua halo", []), "@Semua");
assert.equal(findKnownMention("email a@Nara.com", ["Nara"]), null);
assert.equal(findKnownMention("```\n@Nara\n```", ["Nara"]), null);
assert.equal(findKnownMention("> @Nara dikutip", ["Nara"]), null);
assert.equal(findKnownMention("halo @OrangLain", ["Nara"]), null);
assert.equal(stripKnownMentions("@Nara tolong cek @Semua", ["Nara"]),
  "tolong cek");
assert.equal(stripKnownMentions("```\n@Nara\n```", ["Nara"]), "```\n@Nara\n```");

// stateVersion: snapshot lama ditolak, sama/baru diterima.
assert.equal(isNewerSnapshot(5, 4), false);
assert.equal(isNewerSnapshot(5, 5), true);
assert.equal(isNewerSnapshot(5, 6), true);
assert.equal(isNewerSnapshot(null, 1), true);
assert.equal(isNewerSnapshot(5, undefined), true);

// Patch pesan grup: ganti, tambah, grup tak dikenal.
const groups0 = [{ id: "g1", messages: [
  { id: "m1", status: "sending", content: "" }] }];
const patched = applyGroupMessagePatch(groups0, "g1",
  { id: "m1", status: "done", content: "halo" });
assert.equal(patched[0].messages[0].status, "done");
assert.equal(groups0[0].messages[0].status, "sending"); // tak memutasi
assert.equal(applyGroupMessagePatch(groups0, "g1",
  { id: "m2", status: "queued", content: "" })[0].messages.length, 2);
assert.equal(applyGroupMessagePatch(groups0, "asing",
  { id: "m9", status: "done", content: "" }), groups0);

// Stream text: kumulatif, potongan basi lebih pendek diabaikan.
const streamed = applyStreamText(patched, "group:g1", "m1", "halo dunia");
assert.equal(streamed[0].messages[0].content, "halo dunia");
assert.equal(applyStreamText(streamed, "group:g1", "m1", "halo"), streamed);
assert.equal(applyStreamText(streamed, "direct:u1", "m1", "x".repeat(30)),
  streamed);

// Snapshot pra-patch tidak memundurkan pesan hasil patch.
assert.deepEqual(mergePatchedMessages(
  [{ id: "m1", status: "done", content: "final" }],
  [{ id: "m1", status: "streaming", content: "fin" }],
  new Set(["m1"])),
  [{ id: "m1", status: "done", content: "final" }]);
assert.deepEqual(mergePatchedMessages(
  [{ id: "m1", status: "streaming", content: "panjang sekali" }],
  [{ id: "m1", status: "streaming", content: "pendek" }],
  new Set(["m1"]))[0].content, "panjang sekali");

// Superseded hanya dalam ronde yang sama.
const keyOf = (m) => m.sender;
const roundMsgs = [
  { role: "user", status: "done", content: "satu", sender: "" },
  { role: "assistant", status: "streaming", content: "", sender: "u1" },
  { role: "user", status: "done", content: "dua", sender: "" },
  { role: "assistant", status: "done", content: "jawab", sender: "u1" },
];
assert.equal(isSuperseded(roundMsgs, 1, keyOf), false);
assert.equal(isSuperseded([
  roundMsgs[0], roundMsgs[1],
  { role: "assistant", status: "done", content: "jawab", sender: "u1" },
], 1, keyOf), true);

// UUID pengirim dari payload, bukan nama.
assert.equal(senderUuidOf({ sender: { uuid: "u9" } }), "u9");
assert.equal(senderUuidOf({ senderAccountId: "u8" }), "u8");
assert.equal(senderUuidOf({ senderUuid: "u7" }), "u7");
assert.equal(senderUuidOf({}), "");

// Fingerprint mengikat target/mode/lampiran/isi.
const fpBase = { kind: "grup", id: "g1", content: "ok",
  target: ALL_TARGET, mode: "parallel", attachments: [] };
assert.equal(submissionFingerprint(fpBase), submissionFingerprint({ ...fpBase }));
assert.notEqual(submissionFingerprint(fpBase),
  submissionFingerprint({ ...fpBase, target: "u1" }));
assert.notEqual(submissionFingerprint(fpBase),
  submissionFingerprint({ ...fpBase, mode: "review" }));
assert.notEqual(submissionFingerprint(fpBase),
  submissionFingerprint({ ...fpBase, attachments: [
    { name: "a.png", size: 3, mimeType: "image/png", dataBase64: "AAAA" }] }));
assert.notEqual(submissionFingerprint({ ...fpBase, attachments: [
    { name: "a.png", size: 3, mimeType: "image/png", dataBase64: "AAAA" }] }),
  submissionFingerprint({ ...fpBase, attachments: [
    { name: "a.png", size: 3, mimeType: "image/png", dataBase64: "AAAB" }] }));

// Drain loop: item ketiga yang masuk selagi kirim tetap terkirim.
{
  const queue = [1, 2];
  const sent = [];
  await drainQueueLoop(() => queue.shift(), async (n) => {
    sent.push(n);
    if (n === 2) queue.push(3, 4);
    return true;
  });
  assert.deepEqual(sent, [1, 2, 3, 4]);
  const queue2 = [1, 2];
  const sent2 = [];
  await drainQueueLoop(() => queue2.shift(), async (n) => {
    sent2.push(n);
    return false; // hasil tak diketahui: berhenti, sisa tetap antre
  });
  assert.deepEqual(sent2, [1]);
  assert.deepEqual(queue2, [2]);
}

// Umur kuota per akun + kesegaran dari data tertua + timeout selaras.
const now = 1_700_000_000_000;
assert.match(quotaAgeLabel(null, now), /tidak diketahui/);
assert.match(quotaAgeLabel(now - 5 * 60_000, now), /5 menit lalu/);
assert.match(quotaAgeLabel(now - 2 * 24 * 3600_000, now), /data lama/);
assert.deepEqual(quotaFreshness([
  { percent: 80, syncedAtMs: now - 1000 },
  { percent: 50, syncedAtMs: now - 25 * 3600_000 },
  { percent: 10, syncedAtMs: null },
  { percent: null, syncedAtMs: now },
], now), { counted: 3, oldestMs: now - 25 * 3600_000,
  unknownAge: 1, stale: 1 });
assert.equal(quotaSyncTimeoutMs(0), 35_000);
assert.equal(quotaSyncTimeoutMs(3), 35_000 + 63_000);

// Batas lampiran: jumlah dan total ukuran.
assert.equal(attachmentError([], [1024]), null);
assert.match(attachmentError([1, 1, 1, 1, 1, 1], [1]), /Maksimal 6/);
assert.match(attachmentError([15 * 1024 * 1024], [6 * 1024 * 1024]), /20 MB/);
assert.equal(attachmentError([10 * 1024 * 1024], [10 * 1024 * 1024]), null);

// --- 0.9.28: patch terminal dipertahankan, yang bekerja tidak.
assert.deepEqual(mergePatchedMessages(
  [{ id: "m1", status: "done", content: "final" },
   { id: "m2", status: "streaming", content: "…" },
   { id: "u2", status: "done", content: "lagi" }],
  [{ id: "u1", status: "done", content: "tanya" },
   { id: "u2", status: "done", content: "lagi" }],
  new Set(["m1", "m2"])).map((m) => m.id), ["u1", "m1", "u2"]);
assert.deepEqual(mergePatchedMessages(
  [{ id: "m1", status: "error", content: "" }],
  [], new Set(["m1"])).map((m) => m.id), ["m1"]);
assert.deepEqual(mergePatchedMessages(
  [{ id: "m1", status: "needs_auth", content: "" }],
  [], new Set(["m1"])).length, 1);
assert.equal(TERMINAL_STATUSES.has("streaming"), false);

// Ronde dedupe per pengirim; selesai penuh terbaca 2/2.
const senderOf = (m) => m.sender;
assert.deepEqual(roundProgress([
  { role: "user", status: "done", sender: "" },
  { role: "assistant", status: "streaming", sender: "u1" },
  { role: "assistant", status: "done", sender: "u1" },
  { role: "assistant", status: "done", sender: "u2" },
], senderOf), { working: 0, done: 2, failed: 0, total: 2 });
assert.deepEqual(roundProgress([
  { role: "user", status: "done", sender: "" },
  { role: "assistant", status: "done", sender: "u1" },
  { role: "assistant", status: "streaming", sender: "u1" },
], senderOf), { working: 1, done: 0, failed: 0, total: 1 });

// Final bermedia tanpa teks menggantikan placeholder.
assert.equal(isSuperseded([
  { role: "assistant", status: "streaming", content: "", sender: "u1" },
  { role: "assistant", status: "done", content: "", media: [{}], sender: "u1" },
], 0, keyOf), true);
assert.equal(isSuperseded([
  { role: "assistant", status: "streaming", content: "", sender: "u1" },
  { role: "assistant", status: "done", content: "", media: [], sender: "u1" },
], 0, keyOf), false);

// muse_options: format persis, dedupe, maks 10, fence, belum tertutup.
assert.deepEqual(parseMuseOptions(
  "Pilih:\n[[muse_options]]\n- Gas\n- Tunggu\n- Gas\n[[/muse_options]]"),
  { text: "Pilih:", options: ["Gas", "Tunggu"] });
assert.equal(parseMuseOptions("[[muse_options]]\n" +
  Array.from({ length: 15 }, (_, i) => `- O${i}`).join("\n") +
  "\n[[/muse_options]]").options.length, 10);
{
  const unclosed = parseMuseOptions("Halo\n[[muse_options]]\n- Gas");
  assert.deepEqual(unclosed.options, []);
  assert.ok(!unclosed.text.includes("muse_options"));
  assert.ok(!unclosed.text.includes("- Gas"));
  const fenced = parseMuseOptions(
    "```\n[[muse_options]]\n- Gas\n[[/muse_options]]\n```");
  assert.deepEqual(fenced.options, []);
  assert.ok(fenced.text.includes("[[muse_options]]"));
  assert.deepEqual(parseMuseOptions("tanpa blok"),
    { text: "tanpa blok", options: [] });
}

// Markdown aman: XSS tidak lolos, subset tampil, link hanya http(s).
{
  const xss = renderMarkdown('<script>alert(1)</script> <img src=x onerror=alert(1)>');
  assert.ok(!xss.includes("<script>") && !xss.includes("<img"));
  assert.ok(xss.includes("&lt;script&gt;"));
  assert.ok(!renderMarkdown("[klik](javascript:alert(1))").includes("<a "));
  assert.ok(!renderMarkdown("[klik](data:text/html;base64,AAAA)").includes("<a "));
  assert.match(renderMarkdown("[situs](https://example.com/a?b=1&c=2)"),
    /<a href="https:\/\/example\.com\/a\?b=1&amp;c=2"/);
  assert.match(renderMarkdown("# Judul\n\n**tebal** dan *miring*"),
    /<h3>Judul<\/h3><p><strong>tebal<\/strong> dan <em>miring<\/em><\/p>/);
  assert.match(renderMarkdown("- satu\n- dua"), /<ul><li>satu<\/li><li>dua<\/li><\/ul>/);
  assert.match(renderMarkdown("1. satu\n2. dua"), /<ol>/);
  assert.match(renderMarkdown("> kutip"), /<blockquote>kutip<\/blockquote>/);
  assert.match(renderMarkdown("---"), /<hr>/);
  // Kode dilindungi: markdown di dalamnya tidak diproses, HTML di-escape.
  assert.match(renderMarkdown("`**bukan tebal** <b>`"),
    /<code>\*\*bukan tebal\*\* &lt;b&gt;<\/code>/);
  const fence = renderMarkdown("```js\nconst a = '<x>'; // **tetap**\n```");
  assert.ok(fence.includes("<pre><code>") && fence.includes("&lt;x&gt;") &&
    !fence.includes("<strong>"));
  assert.ok(renderMarkdown("| a | b |").includes("| a | b |")); // tabel = teks
  assert.equal(escapeHtml('<a href="x">'), "&lt;a href=&quot;x&quot;&gt;");
}

// Label sistem & notice anti-Han/path; isi bersih lolos.
assert.equal(hasCjk("步骤"), true);
assert.equal(cleanSystemLabel("步骤一", "Sedang dikerjakan"), "Sedang dikerjakan");
assert.equal(cleanSystemLabel("Review draf", "x"), "Review draf");
assert.equal(cleanSystemLabel("", "Muse"), "Muse");
assert.equal(sanitizeNotice(""), null);
assert.equal(sanitizeNotice(null), null);
assert.match(sanitizeNotice("检测到账号 UUID 归属冲突"), /tidak bisa ditampilkan/);
assert.match(sanitizeNotice("gagal membuka /data/user/0/app/store.db"),
  /tidak bisa ditampilkan/);
assert.equal(sanitizeNotice("Sinkronisasi selesai."), "Sinkronisasi selesai.");

// backgroundUrl: hanya data:image base64 murni.
assert.equal(safeBackgroundUrl("data:image/jpeg;base64,/9j/abc="),
  "data:image/jpeg;base64,/9j/abc=");
assert.equal(safeBackgroundUrl('data:image/png;base64,AAA");}body{display:none}'), "");
assert.equal(safeBackgroundUrl("https://example.com/bg.png"), "");
assert.equal(safeBackgroundUrl("data:image/svg+xml;base64,PHN2Zz4="), "");

// Bukti timeout: pribadi hanya remoteId client:<subId>:, bukan isi sama.
assert.equal(isUnknownProven("direct", "s1", [
  { id: "m1", role: "user", remoteId: null }]), false);
assert.equal(isUnknownProven("direct", "s1", [
  { id: "m1", role: "user", remoteId: "client:s1:123" }]), true);
assert.equal(isUnknownProven("direct", "s1", [
  { id: "m1", role: "user", remoteId: "client:s10:123" }]), false);
assert.equal(isUnknownProven("grup", "s1", [{ id: "s1", role: "user" }]), true);

// Antrean fingerprint sama: buang maks satu.
assert.deepEqual(dropFirstFingerprint(
  [{ fingerprint: "a" }, { fingerprint: "a" }, { fingerprint: "b" }], "a")
  .map((q) => q.fingerprint), ["a", "b"]);
assert.equal(dropFirstFingerprint([{ fingerprint: "a" }], "z").length, 1);

// Antrean persisten basi: mode/target/akun berubah.
assert.equal(queuedSendStaleReason(
  { kind: "grup", mode: "parallel", target: ALL_TARGET },
  { exists: true, canSend: true, mode: "parallel", targetOk: true }), null);
assert.match(queuedSendStaleReason(
  { kind: "grup", mode: "parallel", target: ALL_TARGET },
  { exists: true, canSend: true, mode: "review", targetOk: true }), /mode grup/);
assert.match(queuedSendStaleReason(
  { kind: "grup", mode: "parallel", target: "u9" },
  { exists: true, canSend: true, mode: "parallel", targetOk: false }), /tujuan/);
assert.match(queuedSendStaleReason(
  { kind: "direct", mode: "", target: "" },
  { exists: true, canSend: false }), /belum login/);
assert.match(queuedSendStaleReason(
  { kind: "direct", mode: "", target: "" },
  { exists: false, canSend: false }), /tidak ada/);

// Batas gambar + kebutuhan sinkron kuota.
assert.equal(imageTooLarge(21 * 1024 * 1024), true);
assert.equal(imageTooLarge(1024, 13000, 10), true);
assert.equal(imageTooLarge(1024, 8000, 8000), true);
assert.equal(imageTooLarge(1024, 4000, 3000), false);
assert.equal(quotaNeedsSync([], now), false);
assert.equal(quotaNeedsSync(
  [{ authState: "logged_out", quotaPercent: null }], now), false);
assert.equal(quotaNeedsSync(
  [{ authState: "authenticated", quotaPercent: null, quotaSyncedAtMs: now }], now), true);
assert.equal(quotaNeedsSync(
  [{ authState: "authenticated", quotaPercent: 80, quotaSyncedAtMs: now - 2 * 3600_000 }], now), true);
assert.equal(quotaNeedsSync(
  [{ authState: "authenticated", quotaPercent: 80, quotaSyncedAtMs: now - 60_000 }], now), false);


// Kerangka desktop Tahap 1: shell ada, fitur parkir nonaktif jujur,
// sapaan generik, mobile tidak kena chrome desktop.
const mainSrc = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
const cssSrc = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");
assert.match(mainSrc, /desktopShellHtml\(html\)/);
assert.match(mainSrc, /<h1>Halo<\/h1>/);
assert.doesNotMatch(mainSrc, /Halo, Rehan|Halo, Reyhan/);
// 0.9.35: tombol parkir (Proxy/Masuk/Obrolan samping) dibuang,
// kontrol jendela + panel lipat + rail berlabel + panduan keamanan.
for (const label of ["Akun Terhubung", "Catatan", "Perintah",
  "Tema terang", "Tema gelap", "Ikuti sistem", "Muat ulang",
  "Statistik pemakaian", "Minggu ini", "Chat utama",
  "Mode grup", "Kirim ke", "Pasang ke", "Status terpasang",
  "Panduan keamanan &amp; privasi", "Riwayat cadangan",
  "Tambah akun Muse", "Salin token", "Login lagi", "win-close",
  "toggle-side", "mh-panel-akun-tutup", "rail-lbl",
  "data-tauri-drag-region", "getCurrentWindow"])
  assert.ok(mainSrc.includes(label), label);
assert.doesNotMatch(mainSrc, /Akun Terhubung <span class="badge">Segera/);
assert.match(mainSrc, /APP_VERSION = "0\.9\.48"/);
// 0.9.38: chat bawaan sesudah login, status Terhubung/Belum login
// (bukan Logout), probe identitas backend tidak throw.
for (const label of ["Terhubung", "Belum login", "chatPribadi"])
  assert.ok(mainSrc.includes(label), label);
assert.doesNotMatch(mainSrc, /"Logout" : "Belum diketahui"/);
const probeSrc = readFileSync("src-tauri/src/session_manager/webview_scripts.rs", "utf8");
for (const label of ["const typed =", "const acMuse =", "const pendingHotkey ="])
  assert.ok(probeSrc.includes(label), label);
const lifeSrc = readFileSync("src-tauri/src/session_manager/webview_lifecycle.rs", "utf8");
assert.match(lifeSrc, /target\.lightweight_chat = true/);
// 0.9.39: akar Windows 0.9.38 — probe/init/paint JS termutilasi
// (syntax-error + variabel hilang) sehingga auth tidak pernah
// terdeteksi dan web nempel. Semua JS tertanam wajib syntax-valid
// dan probe stub halaman chat wajib auth:true, halaman login
// wajib loggedOut, kegagalan wajib probeError bersuara.
assert.equal(stripMarkdown("**Judul** dan `kode` [tautan](https://contoh.invalid)"),
  "Judul dan kode tautan");
assert.equal(stripMarkdown("## Halo **dunia**"), "Halo dunia");
for (const label of ["MH-LOGIN-10", "MH-LOGIN-11", "stripMarkdown(cleanContent"])
  assert.ok(mainSrc.includes(label), label);
assert.match(cssSrc, /\.composer \.attach-btn\{height:34px/);
for (const label of ["window.__musehubAuthCheck = authCheck",
  "const providerMail = providerMeta", "probeError",
  "if (!target) return ''"])
  assert.ok(probeSrc.includes(label), label);
for (const label of ["muse_app_url", "try_cookie_auth",
  "escalate_probe_failure", "MH-LOGIN-10", "MH-LOGIN-11",
  "view_instance_id == 0"])
  assert.ok(lifeSrc.includes(label), label);
{
  const jsConsts = [...probeSrc.matchAll(/const (\w+)(?:: &str)? = r#"([\s\S]*?)"#;/g)];
  assert.ok(jsConsts.length >= 6, "konstanta JS tertanam");
  for (const [, name, js] of jsConsts)
    assert.doesNotThrow(
      () => new Function(js.replace(/__[A-Z_]+__/g, "null")), name);
  const probeJs = jsConsts.find(([, n]) => n === "IDENTITY_PROBE_JS")[2];
  const runProbe = (pathname, composer) => {
    const el = { disabled: false, readOnly: false, tagName: "TEXTAREA",
      value: "", getBoundingClientRect: () => ({ width: 400, height: 40 }) };
    const g = { window: null, self: null,
      location: { hostname: "muse.ai", pathname,
        href: "https://muse.ai" + pathname, origin: "https://muse.ai" },
      document: { readyState: "complete", visibilityState: "visible",
        activeElement: null,
        body: { innerText: "Halo data uji", innerHTML: "" },
        querySelectorAll: (sel) =>
          composer && sel.includes("textarea") ? [el] : [],
        querySelector: () => null,
        createElement: () => ({ getContext: () => null }) },
      localStorage: { length: 0, key: () => null, getItem: () => null,
        setItem: () => {} },
      getComputedStyle: () => ({ display: "block", visibility: "visible" }) };
    g.window = g; g.self = g; g.sessionStorage = g.localStorage;
    return JSON.parse(new Function("g",
      "with (g) { return eval(g.__probe); }")({ ...g, __probe: probeJs }));
  };
  assert.equal(runProbe("/", true).auth, true, "probe chat auth");
  assert.equal(runProbe("/login", false).loggedOut, true, "probe login");
  const loading = runProbe("/", false);
  assert.equal(loading.auth, false);
  assert.equal(loading.loggedOut, false, "tanpa composer = loading, bukan logout palsu");
}
// 0.9.36: login tunggu status eksplisit, banner Coba lagi, refresh
// muter+aria-busy, detail akun kecil.
for (const label of ["switchingAccount", "openLogin", "loginErrorHtml",
  "Coba lagi", "aria-busy", "Memuat ulang", "detail-akun",
  "Jendela login Muse belum muncul"])
  assert.ok(mainSrc.includes(label), label);
assert.match(cssSrc, /\.detail-akun \.btn\.block\{width:auto;min-height:32px/);
assert.doesNotMatch(mainSrc, /if \(r\) \{ applySnapshot\(r\); toast\("Selesaikan login/);
assert.match(mainSrc, /desktopActiveKey/);
assert.match(cssSrc, /blur\(14px\) saturate\(160%\)/);
assert.match(cssSrc, /#2f6ae6/);
assert.match(cssSrc, /#16b364/);
assert.match(mainSrc, /rail\("broadcast"/);
assert.match(mainSrc, /rail\("skill"/);
assert.doesNotMatch(mainSrc, /Proxy|Obrolan samping|data-act="noop"/);
assert.doesNotMatch(mainSrc, /cek IP.*selesai|skor IP/i);

// Tahap 2: rumus Beranda hanya akun login, skill persis, aktivitas.
assert.deepEqual(berandaSummary([
  { authState: "authenticated", quotaPercent: 80 },
  { authState: "authenticated", quotaPercent: 40 },
  { authState: "logged_out", quotaPercent: 100 },
  { authState: "unknown", quotaPercent: null },
]), { avg: 60, counted: 2, loggedIn: 2, needLogin: 2 });
assert.equal(berandaSummary([{ authState: "logged_out", quotaPercent: 50 }]).avg, null);
assert.deepEqual(parseGithubRepo("https://github.com/DietrichGebert/ponytail"),
  { owner: "DietrichGebert", repo: "ponytail",
    url: "https://github.com/DietrichGebert/ponytail" });
assert.equal(parseGithubRepo("https://evil.example/a/b"), null);
assert.equal(parseGithubRepo("github.com/a/b"), null);
assert.equal(skillInstallMessage("https://github.com/a/b"),
  "https://github.com/a/b tolong install ini dan pakai sebagai skill saya");
assert.equal(skillRemoveMessage("https://github.com/a/b"),
  "tolong hapus skill kamu yang pernah kepasang https://github.com/a/b");
assert.doesNotMatch(mainSrc, /pasang skill ini|skill ini mohon di hapus/);
// Katalog skill: 79 entri unik, URL GitHub valid, urut bintang desc.
assert.equal(SKILL_CATALOG.length, 79);
assert.equal(new Set(SKILL_CATALOG.map((k) => k.url)).size, 79);
assert.match(SKILL_CATALOG_DATE, /^\d{4}-\d{2}-\d{2}$/);
for (const [i, k] of SKILL_CATALOG.entries()) {
  assert.equal(k.url, `https://github.com/${k.repo}`, k.repo);
  assert.ok(parseGithubRepo(k.url), k.url);
  assert.ok(k.name && k.kegunaan && SKILL_CATEGORIES.includes(k.kategori), k.repo);
  assert.ok(Number.isInteger(k.stars) && k.stars > 0, k.repo);
  if (i) assert.ok(SKILL_CATALOG[i - 1].stars >= k.stars, "urut bintang desc");
}
for (const label of ["Katalog", "Terpasang", "Install", "skill-kategori",
  "Permintaan terkirim", "Diminta hapus"])
  assert.ok(mainSrc.includes(label), label);
assert.equal(activityClass("waiting_approval"), "persetujuan");
assert.equal(activityClass("done"), "selesai");
assert.equal(activityClass("streaming"), "aktif");
assert.match(mainSrc, /Token punya/);
assert.match(mainSrc, /Diminta hapus/);
assert.match(mainSrc, /let cuStatus: ComputerUseStatus \| null = null/);
assert.match(cssSrc, /@media \(min-width:900px\)/);
assert.match(cssSrc, /\.desk-top,\.desk-rail,\.desk-side,\.desk-head\{display:none\}/);
assert.match(cssSrc, /#2563eb/);

// Tahap 3: label/validasi keamanan jujur, kontrak backend persis.
assert.equal(computerKindLabel("open_app"), "Buka aplikasi");
assert.equal(computerKindLabel("type_text"), "Ketik teks");
assert.equal(computerKindLabel("click"), "Klik");
assert.equal(computerKindLabel("asing"), "Aksi lain");
assert.equal(computerDetailError("open_app", "Notepad"), null);
assert.match(computerDetailError("open_app", "  "), /wajib diisi/);
assert.match(computerDetailError("shell", "rm"), /tidak dikenal/);
assert.match(computerDetailError("click", "x".repeat(501)), /500/);
assert.match(computerDetailError("type_text", "a\u0001b"), /karakter kontrol/);
assert.match(computerStatusLabel(null), /belum terbaca/);
assert.match(computerStatusLabel(
  { enabled: true, platformSupported: false, pending: [] }), /tidak didukung/);
assert.match(computerStatusLabel(
  { enabled: true, platformSupported: true, pending: [{}] }), /1 aksi menunggu/);
assert.match(computerStatusLabel(
  { enabled: false, platformSupported: true, pending: [] }), /^Mati/);
assert.match(bridgeStatusLabel(
  { enabled: true, listening: true, port: 4317 }), /loopback port 4317/);
assert.match(bridgeStatusLabel(
  { enabled: true, listening: false, port: null }), /belum mendengarkan/);
assert.match(remoteStatusLabel(
  { enabled: true, listening: true, address: "127.0.0.1:4318" }),
  /127\.0\.0\.1:4318.*bukan internet publik/);
assert.equal(normalizeBackupJadwal("mingguan"), "mingguan");
assert.equal(normalizeBackupJadwal("acak"), "harian");
assert.equal(backupJadwalLabel("mingguan"), "Mingguan");
assert.equal(secTimeLabel(null, "belum pernah"), "belum pernah");
assert.equal(secTimeLabel(""), "belum diketahui");
assert.match(secTimeLabel("2026-12-31T10:00:00"), /2026/);
assert.match(secTimeLabel(String(now)), /2023/);
assert.match(secTimeLabel(String(now / 1000)), /2023/);
assert.equal(appendTranscript("", " halo  dunia "), "halo dunia");
assert.equal(appendTranscript("sudah ada", "lanjutan"), "sudah ada lanjutan");
assert.equal(appendTranscript("tetap", "  "), "tetap");
assert.equal(speechErrorLabel("aborted"), null);
assert.match(speechErrorLabel("not-allowed"), /Izin mikrofon ditolak/);
assert.match(speechErrorLabel("no-speech"), /Tidak ada suara/);
for (const cmd of ["computer_use_status", "computer_use_set_enabled",
    "computer_use_request", "computer_use_resolve", "computer_use_kill",
    "extension_bridge_status", "extension_bridge_set_enabled",
    "remote_access_status", "remote_access_set_enabled",
    "backup_auto_status", "backup_auto_set"])
  assert.ok(mainSrc.includes(`"${cmd}"`), cmd);
assert.match(mainSrc, /muat folder extension\/ manual/);
assert.match(mainSrc, /tanpa sinkronisasi cookie/);
assert.match(mainSrc, /Kill switch/);
assert.match(mainSrc, /Audit log terakhir/);
assert.match(mainSrc, /Minta aksi \(masuk antrean\)/);
assert.match(mainSrc, /Belum pernah berjalan/);
assert.match(mainSrc, /webkitSpeechRecognition/);
assert.match(mainSrc, /Mikrofon tidak tersedia di perangkat ini/);
assert.match(mainSrc, /Mendengarkan…/);
assert.doesNotMatch(mainSrc, /secPrefs|Fondasi .* aktif — fiturnya belum tersedia/);
assert.match(cssSrc, /\.sec-detail/);
assert.match(cssSrc, /\.icon-btn\.mic-on/);

// Regresi Tahap 3 frontend: kuota Beranda (rata-rata, reset, umur
// data) hanya akun login; skill record hasil filter memakai indeks
// asli dan tombol kartunya memasang record itu; render identik
// tidak membangun ulang DOM; 4 mode grup + pesan persis.
assert.match(mainSrc, /const fresh = quotaFreshness\(logged\.map/);
assert.match(mainSrc, /const resetLabel = logged\.map/);
assert.doesNotMatch(mainSrc, /quotaFreshness\(list\.map/);
assert.match(mainSrc, /skillRecords\(\)\.map\(\(r, i\) => \(\{ r, i \}\)\)\.filter/);
assert.match(mainSrc, /data-act="pasang-skill" data-arg="\$\{esc\(k\.url\)\}"/);
assert.match(mainSrc, /SKILL_CATALOG\.find\(\(k\) => k\.url === arg\)/);
assert.match(mainSrc, /skillRemoveMessage\(rec\.repoUrl/);
assert.match(mainSrc, /if \(fullHtml === lastHtml\) return;/);
for (const mode of ["parallel", "review", "a2a_relay", "commander"])
  assert.ok(mainSrc.includes(`id: "${mode}"`), mode);
assert.match(mainSrc, /\{ text: prompt, optionKey: `broadcast:/);
assert.match(mainSrc, /baseAt >= 0 \? all\.slice\(baseAt \+ 1\)/);
assert.doesNotMatch(mainSrc, /run\.at - 5000/);

// Regresi Tahap 4: filter akun terhubung, catatan, palet, jadwal backup.
const akunT4 = [
  { alias: "Aira", role: "utama", accountEmail: "aira@x.id", authState: "authenticated" },
  { alias: "Otak", role: "hub", accountEmail: null, authState: "logged_out" },
  { alias: "Coding", role: null, accountEmail: null, authState: "unknown" },
];
assert.equal(filterAccounts(akunT4, "", "semua").length, 3);
assert.deepEqual(filterAccounts(akunT4, "", "terhubung").map((a) => a.alias), ["Aira"]);
assert.deepEqual(filterAccounts(akunT4, "", "belum").map((a) => a.alias), ["Otak", "Coding"]);
assert.deepEqual(filterAccounts(akunT4, "aira utama", "semua").map((a) => a.alias), ["Aira"]);
assert.equal(filterAccounts(akunT4, "tidak-ada", "semua").length, 0);
assert.ok(matchQuery(["Halo Dunia"], "halo dun"));
assert.ok(!matchQuery(["Halo"], "halo dunia"));

const catatanT4 = [
  { judul: "lama", isi: "a", pin: false, updatedAt: 100 },
  { judul: "pin lama", isi: "b", pin: true, updatedAt: 50 },
  { judul: "baru", isi: "c", pin: false, updatedAt: 200 },
];
assert.deepEqual(sortNotes(catatanT4).map((n) => n.judul),
  ["pin lama", "baru", "lama"]);
assert.equal(catatanT4[0].judul, "lama"); // asal tidak berubah
assert.deepEqual(filterNotes(catatanT4, "PIN").map((n) => n.judul), ["pin lama"]);
assert.equal(noteError("judul", "isi", 0, true), null);
assert.match(noteError(" ", " ", 0, true), /kosong/);
assert.match(noteError("a".repeat(NOTE_MAX_TITLE + 1), "x", 0, true), /Judul maksimal/);
assert.match(noteError("x", "a".repeat(NOTE_MAX_BODY + 1), 0, true), /Isi catatan maksimal/);
assert.match(noteError("x", "y", NOTE_MAX_COUNT, true), /hapus yang lama/);
assert.equal(noteError("x", "y", NOTE_MAX_COUNT, false), null);

const paletT4 = [
  { label: "Beranda", sub: "Halaman" },
  { label: "Aira", sub: "Akun · Terhubung" },
  { label: "Backup sekarang", sub: "Aksi" },
];
assert.equal(filterPalette(paletT4, "").length, 3);
assert.deepEqual(filterPalette(paletT4, "backup").map((i) => i.label),
  ["Backup sekarang"]);
assert.deepEqual(filterPalette(paletT4, "akun terhubung").map((i) => i.label),
  ["Aira"]);
assert.equal(paletteNextIndex(0, 1, 3), 1);
assert.equal(paletteNextIndex(2, 1, 3), 0);
assert.equal(paletteNextIndex(0, -1, 3), 2);
assert.equal(paletteNextIndex(0, 1, 0), -1);

assert.ok(backupDue(null, 1000, "harian"));
assert.ok(!backupDue(1000, 1000 + 86_400_000 - 1, "harian"));
assert.ok(backupDue(1000, 1000 + 86_400_000, "harian"));
assert.ok(!backupDue(1000, 1000 + 86_400_000, "mingguan"));
assert.ok(backupDue(1000, 1000 + 7 * 86_400_000, "mingguan"));
assert.match(backupAutoLabel(null), /belum terbaca/);
assert.match(backupAutoLabel({ enabled: false, jadwal: "harian" }), /^Mati/);
assert.match(backupAutoLabel({ enabled: true, jadwal: "mingguan" }),
  /Aktif, jadwal mingguan\./);
assert.match(backupAutoLabel(
  { enabled: true, jadwal: "harian", waitingPassword: true }),
  /menunggu kata sandi backup\. Backup belum dibuat/);
// Waktu backend angka epoch (bukan string) tidak crash.
assert.match(secTimeLabel(now), /2023/);
assert.match(secTimeLabel(null, "belum pernah"), /belum pernah/);
assert.match(speechErrorLabel("language-not-supported"), /tidak didukung/);
for (const cmd of ["catatan_list", "catatan_simpan", "catatan_hapus"])
  assert.ok(mainSrc.includes(`"${cmd}"`), cmd);
assert.match(mainSrc, /Akun Terhubung/);
assert.match(mainSrc, /data-act="buka-palet"/);
assert.match(mainSrc, /aria-activedescendant/);
assert.match(mainSrc, /Dikte berhenti/);
assert.match(mainSrc, /menunggu kata sandi/i);
assert.doesNotMatch(mainSrc, /Kontak — segera|Catatan — segera|Perintah Ctrl K — segera/);

// Tahap 5: heartbeat ekstensi, pairing remote dua sisi, expiry antrean.
const t5 = 1_800_000_000_000;
assert.equal(secEpochMs(t5), t5);
assert.equal(secEpochMs(t5 / 1000), t5);
assert.equal(secEpochMs(null), null);
assert.equal(secEpochMs("bukan waktu"), null);
assert.equal(expiryLabel(null, t5), "");
assert.equal(expiryLabel(undefined, t5), "");
assert.match(expiryLabel(t5 + 60_000, t5), /^Kedaluwarsa /);
assert.match(expiryLabel(t5 - 60_000, t5), /^Sudah kedaluwarsa /);
// Heartbeat: field absen = tidak diketahui, bukan dikarang terhubung.
assert.equal(extensionConnLabel(null, t5).state, "tidak-diketahui");
assert.equal(extensionConnLabel({ enabled: false }, t5).state, "belum");
assert.equal(extensionConnLabel(
  { enabled: true, connected: true }, t5).state, "terhubung");
assert.equal(extensionConnLabel(
  { enabled: true, connected: false, lastHeartbeatAt: t5 }, t5).state, "belum");
assert.equal(extensionConnLabel(
  { enabled: true, lastHeartbeatAt: t5 - 10_000 }, t5).state, "terhubung");
assert.equal(extensionConnLabel(
  { enabled: true, lastHeartbeatAt: t5 - 600_000 }, t5).state, "belum");
assert.equal(extensionConnLabel({ enabled: true }, t5).state, "tidak-diketahui");
assert.match(extensionConnLabel({ enabled: true }, t5).label,
  /belum bisa dipastikan/);
assert.equal(pairingCodeError("AB12-CD34"), null);
assert.match(pairingCodeError("  "), /wajib diisi/);
assert.match(pairingCodeError("ab"), /4–64/);
assert.match(pairingCodeError("AB 12"), /spasi/);
assert.deepEqual(normalizePairingRequests([
  { id: "r1", deviceName: "Laptop", createdAt: t5, expiresAt: t5 + 1 },
  { requestId: "r2", name: "HP", status: "pending" },
  { id: "r3", status: "approved" },
  { deviceName: "tanpa id" },
]).map((r) => r.id), ["r1", "r2"]);
assert.deepEqual(normalizePairingRequests(
  { requests: [{ id: "r9", label: "Tablet" }] })[0].deviceName, "Tablet");
// Bentuk backend persis: state "menunggu" lolos, "disetujui" tersaring.
assert.deepEqual(normalizePairingRequests([
  { id: "r1", deviceName: "HP", requestedAt: t5, expiresAt: t5 + 1,
    state: "menunggu" },
  { id: "r2", deviceName: "Laptop", state: "disetujui" },
]).map((r) => [r.id, r.createdAt]), [["r1", t5]]);
assert.deepEqual(normalizePairingRequests(null), []);
assert.deepEqual(normalizePairingRequests("rusak"), []);
assert.deepEqual(normalizeRemoteSessions({ sessions: [
  { id: "s1", deviceName: "Laptop", address: "192.168.1.9:4318" },
  { sessionId: "s2", active: false },
  { name: "tanpa id" },
] }).map((s) => s.id), ["s1"]);
assert.deepEqual(normalizeRemoteSessions(undefined), []);
// Bentuk backend persis: startedAt -> connectedAt, active false tersaring.
assert.deepEqual(normalizeRemoteSessions([
  { id: "s1", deviceName: "HP", startedAt: t5, expiresAt: t5 + 1,
    lastSeenAt: t5, active: true },
]).map((x) => [x.id, x.connectedAt]), [["s1", t5]]);
assert.deepEqual(normalizePairingCode(
  { code: "AB12", expiresAt: t5 }), { code: "AB12", expiresAt: t5 });
assert.deepEqual(normalizePairingCode({ pairingCode: "XY99" }),
  { code: "XY99", expiresAt: null });
// Hasil remote_pairing_create_code = RemoteAccessStatus backend persis.
assert.deepEqual(normalizePairingCode(
  { enabled: true, pairingCode: "AB12CD34", pairingCodeExpiresAt: t5 }),
  { code: "AB12CD34", expiresAt: t5 });
assert.equal(normalizePairingCode({}), null);
assert.equal(normalizePairingCode(null), null);
for (const cmd of ["remote_pairing_create_code", "remote_requests_list",
    "remote_request_resolve", "remote_pairing_join", "remote_session_revoke"])
  assert.ok(mainSrc.includes(`"${cmd}"`), cmd);
// Nama command lama yang tidak ada di backend tidak boleh dipakai lagi.
for (const cmd of ["remote_pairing_create", "remote_pairing_requests",
    "remote_pairing_resolve"])
  assert.ok(!mainSrc.includes(`"${cmd}"`), cmd);
assert.ok(mainSrc.includes("sec-remote-address"), "input alamat tuan rumah");
assert.match(mainSrc, /HTTP tanpa TLS/);
assert.match(mainSrc, /nextToken|token berikutnya/);
assert.match(mainSrc, /belum tersedia/);
assert.match(mainSrc, /Load unpacked/);
assert.match(mainSrc, /chrome:\/\/extensions/);
assert.match(mainSrc, /belum bisa lewat internet publik/);
assert.match(mainSrc, /Cabut sesi/);
assert.match(mainSrc, /expiryLabel\(a\.expiresAt/);
assert.match(cssSrc, /\.sec-steps/);

console.log("test-chat-logic: semua lolos");

// 0.9.40: scroll tidak loncat (restore instan, stick 100px, tombol
// Pesan baru, desk-scroll dipulihkan), glass transparan, kuota
// berkode spesifik (bukan fetch_failed mentah).
assert.doesNotMatch(cssSrc, /\.chat-scroll\{scroll-behavior:smooth/);
assert.doesNotMatch(cssSrc, /\.desk-scroll,\.chat-scroll[^}]*scroll-behavior:smooth/);
for (const label of ["chatStick", "chatNewBelow", "forceChatBottom",
  "pesan-baru", "Pesan baru", "preventScroll: true",
  "prevDeskTop", "MH-KUOTA-04", "MH-KUOTA-08"])
  assert.ok(mainSrc.includes(label), label);
assert.match(cssSrc, /--glass:rgba\(255,255,255,\.34\)/);
assert.match(cssSrc, /backdrop-filter:blur\(12px\) saturate\(150%\)/);
assert.match(cssSrc, /prefers-reduced-transparency/);
const protoSrc = readFileSync("src-tauri/src/protocol_muse.rs", "utf8");
for (const label of ["MH-KUOTA-04", "MH-KUOTA-05", "MH-KUOTA-06", "MH-KUOTA-07"])
  assert.ok(protoSrc.includes(label), label);
const directSrc = readFileSync(
  "src-tauri/src/session_manager/direct_chat.rs", "utf8");
assert.doesNotMatch(directSrc, /"fetch_failed"/);
assert.ok(directSrc.includes("sesi ditolak server, login lagi ({reason})"));

// 0.9.41: kuota HTTP persis di UI, discovery luas, header Next,
// cache id terbukti, scrollbar tipis transparan hover/scrolling.
assert.equal(quotaErrorLabel("MH-KUOTA-05 HTTP 404"), "MH-KUOTA-05 HTTP 404");
assert.equal(quotaErrorLabel(new Error("MH-KUOTA-05 HTTP 405")),
  "MH-KUOTA-05 HTTP 405");
assert.equal(quotaErrorLabel("MH-KUOTA-06"), "MH-KUOTA-06");
assert.equal(quotaErrorLabel("apa pun"), null);
  assert.equal(
    quotaErrorLabel("MH-KUOTA-05 HTTP 500 jalur:billing:404,aksi:500"),
    "MH-KUOTA-05 HTTP 500 jalur:billing:404,aksi:500");
assert.match(quotaSyncMessage(1, 0, "MH-KUOTA-05 HTTP 404"),
  /MH-KUOTA-05 HTTP 404/);
assert.match(mainSrc, /quotaErrorLabel\(e instanceof Error/);
assert.match(mainSrc, /mh-scrolling/);
assert.match(mainSrc, /passive: true/);
assert.match(mainSrc, /quotaNeedsSync\(\[a\], Date\.now\(\)\)/);
for (const label of ["MH-KUOTA-05 HTTP {status}", "next-router-state-tree",
  "from_static(\"rsc\")", "saturating_sub(2000)", "paths.len() >= 64",
  "cache_proven_sub_action", "HTTP 404",
  "HTTP 405", "HTTP 500", "percentRemaining", "usageRatio"])
  assert.ok(protoSrc.includes(label), label);
assert.ok(directSrc.includes("server menolak permintaan kuota ({reason})"));
const libSrc = readFileSync("src-tauri/src/lib.rs", "utf8");
assert.ok(libSrc.includes("first_failure"));
assert.match(cssSrc, /::-webkit-scrollbar\{width:6px;height:6px\}/);
assert.match(cssSrc, /::-webkit-scrollbar-track\{background:transparent\}/);
assert.match(cssSrc, /::-webkit-scrollbar-thumb\{background:transparent/);
assert.match(cssSrc, /:hover::-webkit-scrollbar-thumb/);
assert.match(cssSrc, /\.mh-scrolling::-webkit-scrollbar-thumb/);
assert.match(cssSrc, /scrollbar-width:thin;scrollbar-color:transparent transparent/);
assert.doesNotMatch(cssSrc, /::-webkit-scrollbar\{width:10px/);
console.log("test-chat-logic 0.9.41: semua lolos");

// 0.9.42: akar grup (Terhubung+error basi tetap eligible),
// keterangan mode persis, kuota 500 + alasan server aman,
// avatar Muse standar tanpa foto profil akun, bubble bukan WA,
// panel grup lega, scroll patch parsial + cache markdown.
assert.equal(groupMemberEligible("authenticated", true), true);
assert.equal(groupMemberEligible("authenticated", false), true);
assert.equal(groupMemberEligible("unknown", true), false);
assert.equal(groupMemberEligible("unknown", false), true);
assert.equal(groupMemberEligible("logged_out", false), false);
assert.match(GROUP_MODE_DESC.parallel, /Semua jawab barengan, bandingin jawaban/);
assert.match(GROUP_MODE_DESC.review, /Satu bikin, lain ngoreksi\. Minimal 2/);
assert.match(GROUP_MODE_DESC.a2a_relay, /Bergiliran nyambungin/);
assert.match(GROUP_MODE_DESC.commander, /Pemimpin bagi tugas, lalu satukan hasil/);
assert.match(modeHint("parallel", "__all__", 2), /bandingin jawaban/);
assert.match(modeHint("review", "__all__", 1), /Minimal 2/);
assert.equal(
  quotaErrorLabel("MH-KUOTA-05 HTTP 500 alasan server: Server Action tidak ditemukan"),
  "MH-KUOTA-05 HTTP 500 — alasan server: Server Action tidak ditemukan");
assert.match(quotaSyncMessage(1, 0,
  "MH-KUOTA-05 HTTP 500 alasan server: digest abc"),
  /HTTP 500 — alasan server: digest abc/);
for (const label of ["groupMemberEligible", "museAvatarSvg", "avatarChoice",
  "scheduleStreamRender", "mdCached", "grup-panel", "mode-desc",
  "foto profil akun tidak dipakai"])
  assert.ok(mainSrc.includes(label), label);
assert.doesNotMatch(mainSrc, /safeImg\(a\.avatarUrl\)/);
assert.doesNotMatch(mainSrc, /safeImg\(a\?\.avatarUrl\)/);
for (const label of ["quota_stale_suspect", "HTTP 500", "QUOTA_VARIANTS",
  "quota_server_reason", "alasan server:", "includeAgreement"])
  assert.ok(protoSrc.includes(label), label);
const groupSrc = readFileSync(
  "src-tauri/src/session_manager/group_chat.rs", "utf8");
assert.ok(groupSrc.includes("group_member_eligible"));
assert.ok(directSrc.includes("if !was_authenticated"));
assert.doesNotMatch(cssSrc, /#efeae2|#d9fdd3|#0b141a|#005c4b|#53bdeb/);
assert.match(cssSrc, /\.bubble\{border-radius:18px 18px 18px 7px/);
assert.match(cssSrc, /\.bubble\.tail::after\{display:none\}/);
assert.match(cssSrc, /content-visibility:auto/);
assert.match(cssSrc, /\.desk-profile\.grup-panel\{width:228px/);
assert.match(cssSrc, /\.detail-akun \.profile-head,\.detail-akun \.card\{backdrop-filter:none/);
console.log("test-chat-logic 0.9.42: semua lolos");

// 0.9.43: webview login buka-tutup. Bar Tutup hanya saat login
// view dibuka; Terhubung chat bawaan tidak; Buka Muse tetap.
assert.equal(loginViewBarVisible("", "logged_out", true), false);
assert.equal(loginViewBarVisible("uji-3", "logged_out", true), true);
assert.equal(loginViewBarVisible("uji-3", "unknown", true), true);
assert.equal(loginViewBarVisible("uji-1", "authenticated", true), false);
assert.equal(loginViewBarVisible("uji-1", "authenticated", undefined), false);
assert.equal(loginViewBarVisible("uji-1", "authenticated", false), true);
for (const label of ["hide_login_view", "tutup-login", "Tutup / Kembali",
  "loginViewAccount", "syncDesktopLayout", "set_desktop_left_pane_width",
  "Buat dulu akun", "browser biasa", "You can",
  "Sinkronkan kuota"])
  assert.ok(mainSrc.includes(label), label);
const lifecycleSrc = readFileSync(
  "src-tauri/src/session_manager/webview_lifecycle.rs", "utf8");
const modSrc = readFileSync("src-tauri/src/session_manager/mod.rs", "utf8");
assert.ok(lifecycleSrc.includes("pub async fn hide_login_view"));
assert.ok(lifecycleSrc.includes("locked.login_view_key = Some(key.clone())"));
assert.ok(modSrc.includes("login_view_foreground"));
assert.ok(modSrc.includes("pub login_view_account"));
// hide tidak boleh menutup webview/logout: badan fungsi tanpa close.
const hideBody = lifecycleSrc.slice(
  lifecycleSrc.indexOf("pub async fn hide_login_view"),
  lifecycleSrc.indexOf("pub async fn set_modal_active"));
assert.doesNotMatch(hideBody, /\.close\(\)|clear_account|logout/i);
assert.match(cssSrc, /\.login-bar\{display:flex/);
assert.match(cssSrc, /\.desk-main \.login-bar\{/);
console.log("test-chat-logic 0.9.44: semua lolos");

// 0.9.44: hide visual backend tanpa gerbang cache + park offscreen
// + native visible + sapu yatim/popup; frontend selalu invoke hide;
// kuota 409 tersangka usang + label HTTP persis.
assert.equal(
  quotaErrorLabel("MH-KUOTA-05 HTTP 409 alasan server: conflict"),
  "MH-KUOTA-05 HTTP 409 — alasan server: conflict");
assert.match(quotaSyncMessage(1, 0, "MH-KUOTA-05 HTTP 409"),
  /MH-KUOTA-05 HTTP 409/);
for (const label of ["park_and_hide_account_webview",
  "show_account_webview_visual", "desktop_park_rect",
  "is_orphan_account_label", "set_desktop_webview_visual_visible",
  "auth-popup-"])
  assert.ok(modSrc.includes(label), label);
assert.doesNotMatch(modSrc, /fn should_hide_webview/);
assert.ok(lifecycleSrc.includes("invalidate_webview_layout_cache"));
assert.ok(lifecycleSrc.includes("set_desktop_webview_visual_visible(&wv, false)"));
const platformSrc = readFileSync("src-tauri/src/platform.rs", "utf8");
for (const label of ["SetIsVisible", "SW_HIDE", "SW_SHOWNOACTIVATE",
  "set_windows_webview_visual_visible", "setHidden"])
  assert.ok(platformSrc.includes(label), label);
// Frontend hide tanpa early-return state kosong.
const hideFn = mainSrc.slice(mainSrc.indexOf("function hideLoginView"),
  mainSrc.indexOf("function loginBarHtml"));
assert.doesNotMatch(hideFn, /if \(!snap\?\.loginViewAccount/);
assert.ok(hideFn.includes('invoke<Snapshot>("hide_login_view")'));
for (const label of ["HTTP 409", "quota_cross_combos"])
  assert.ok(protoSrc.includes(label), label);
console.log("test-chat-logic 0.9.44 hide-visual+kuota409: semua lolos");

// 0.9.45 AKAR bug hide Windows: hide_login_view tidak terdaftar
// di APP_COMMANDS build.rs + capability manager.json sehingga
// invoke ditolak ACL Tauri dan catch menelannya. Anti-regresi:
// SEMUA command yang di-invoke frontend wajib terdaftar di
// build.rs DAN capability (allow-<kebab>), termasuk
// hide_login_view + remote_pairing_*/remote_request*/
// remote_session_revoke yang sama-sama hilang.
{
  const buildSrc = readFileSync("src-tauri/build.rs", "utf8");
  const capSrc = readFileSync("src-tauri/capabilities/manager.json", "utf8");
  const invoked = [...new Set(
    [...mainSrc.matchAll(/invoke(?:<[^>]*>)?\(\s*"([a-z_]+)"/g)]
      .map((m) => m[1]))];
  assert.ok(invoked.includes("hide_login_view"));
  for (const cmd of invoked) {
    assert.ok(buildSrc.includes(`"${cmd}"`),
      `${cmd} wajib ada di APP_COMMANDS build.rs`);
    assert.ok(capSrc.includes(`"allow-${cmd.replaceAll("_", "-")}"`),
      `${cmd} wajib allow- di capabilities/manager.json`);
  }
  // Frontend hide: retry + hasil boolean, toast Tutup jujur.
  const hideFn45 = mainSrc.slice(mainSrc.indexOf("async function hideLoginView"),
    mainSrc.indexOf("function loginBarHtml"));
  assert.match(hideFn45, /attempt < 2/);
  assert.match(hideFn45, /return true/);
  assert.match(hideFn45, /return false/);
  assert.ok(mainSrc.includes("MH-LOGIN-12"));
  assert.ok(mainSrc.includes("await hideLoginView()"));
  // Kuota 409: varian agreement-false + invalidasi cache.
  for (const label of ["quota_is_http_409", "includeAgreement\\\":false",
    "quota_should_clear_cache", "clear_cached_sub_action_if_stale"])
    assert.ok(protoSrc.includes(label), label);
  // 0.9.46 overflow: grid kartu bersama wajib minmax(0,1fr),
  // anak grid min-width:0, meta overflow-wrap:anywhere.
  for (const sel of [".recent-grid{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr)",
    ".token-info{display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1fr)",
    ".recent-grid>*,.token-info>*", "overflow-wrap:anywhere"])
    assert.ok(cssSrc.includes(sel), sel);
  assert.ok(!/\.recent-grid\{display:grid;grid-template-columns:1fr 1fr/.test(cssSrc));
  // 0.9.46 kuota: kandidat id bergantian + rute alternatif root.
  for (const label of ["extract_muse_sub_action_ids_from_script",
    "quota_alt_route", "fresh_ids.into_iter().take(4)"])
    assert.ok(protoSrc.includes(label), label);
  // 0.9.47 banner/toast wrap + panel grup ramping + mode terbaca.
  for (const sel of [".banner{flex-wrap:wrap;max-width:100%",
    ".banner>.grow{flex:1 1 220px;overflow-wrap:anywhere}",
    ".toast{overflow-wrap:anywhere;min-width:0}",
    ".desk-chat-col.grup-panel{width:168px",
    ".desk-profile.grup-panel{width:228px",
    ".desk-chat-col.grup-panel{width:138px",
    ".desk-profile.grup-panel{width:188px",
    ".mode-desc{font-size:12px"])
    assert.ok(cssSrc.includes(sel), sel);
  assert.ok(!cssSrc.includes(".desk-profile.grup-panel{width:268px"));
  // 0.9.47 kuota unavailable: exact/window, silang id x varian,
  // alasan persis Server Action unavailable.
  for (const label of ["extract_muse_sub_action_ids_split",
    "quota_cross_combos", "quota_first_hex_token",
    "Server Action unavailable"])
    assert.ok(protoSrc.includes(label), label);
  // 0.9.48 kuota fokus tunggal: jalur alternatif Rust +
  // webview callServer hidup lagi (assignment tidak boleh hilang).
  for (const label of ["/api/billing/summary", "/api/auth/check",
    "/api/profile", "fetch_quota_endpoint", "quota_deployment_id",
    "x-deployment-id", "quota_used_percent_from_label", "jalur:"])
    assert.ok(protoSrc.includes(label), label);
  for (const label of ["window.__musehubSubActionId = mAct[1]",
    "window.__musehubSubModId = chunk[i - 1]",
    "window.__musehubPreloadModId = parseInt(mPre[1], 10)",
    "window.__musehubQuotaDetail = detail",
    "window.__musehubQuota = obj",
    "const cachedV2 = localStorage.getItem",
    "__musehubQuotaInflight", "__musehubQuotaDiag",
    "route: 'flight'", "route: 'dom-settings'",
    "'/api/billing/summary'"])
    assert.ok(probeSrc.includes(label), label);
  // Lease/token tidak dipakai untuk kuota (efek samping VM).
  assert.ok(!protoSrc.includes('fetch_quota_endpoint(&client, &cookie, "lease"'));
}
console.log("test-chat-logic 0.9.48 kuota-jalur-alternatif: semua lolos");
