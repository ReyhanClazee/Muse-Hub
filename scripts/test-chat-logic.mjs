import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import {
  accountLabel, errorCode, errorText, quotaSyncMessage, greeting,
  clampPercent, quotaSummary, tickState, workingLabel, roundProgress,
  ALL_TARGET, AUTO_TARGET, groupTargetPayload, workflowLabel, attachmentError,
  modeHint, findKnownMention, stripKnownMentions, isNewerSnapshot,
  applyGroupMessagePatch, applyStreamText, mergePatchedMessages,
  isSuperseded, senderUuidOf, submissionFingerprint, drainQueueLoop,
  quotaAgeLabel, quotaFreshness, quotaSyncTimeoutMs,
  TERMINAL_STATUSES, hasCjk, cleanSystemLabel, sanitizeNotice,
  safeBackgroundUrl, isUnknownProven, dropFirstFingerprint,
  queuedSendStaleReason, imageTooLarge, quotaNeedsSync,
  parseMuseOptions, renderMarkdown, escapeHtml, berandaSummary,
  parseGithubRepo, skillInstallMessage, skillRemoveMessage, activityClass,
  computerKindLabel, computerDetailError, computerStatusLabel,
  bridgeStatusLabel, remoteStatusLabel, normalizeBackupJadwal,
  backupJadwalLabel, secTimeLabel, appendTranscript, speechErrorLabel,
} from "../src/chat_logic.ts";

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
assert.match(modeHint("commander", ALL_TARGET, 3), /membagi tugas ke anggota terpilih/);
assert.match(modeHint("commander", AUTO_TARGET, 3), /satu pekerja/);
assert.match(modeHint("commander", ALL_TARGET, 1), /butuh minimal/);
assert.match(modeHint("a2a_relay", ALL_TARGET, 3), /berurutan melewati semua/);
assert.match(modeHint("review", "u1", 3), /minimal 2 peserta/);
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
// Rombak visual persis acuan: Kontak/Proxy/Catatan tanpa badge Segera,
// tema aria persis, versi 0.9.31, token salin dari status backend.
for (const label of ["Kontak", "Proxy", "Catatan", "Perintah", "Masuk",
  "Tema terang", "Tema gelap", "Ikuti sistem", "Muat ulang",
  "Statistik pemakaian", "Minggu ini", "Chat utama", "Obrolan samping",
  "Mode grup", "Kirim ke", "Pasang ke", "Status terpasang",
  "Ketentuan privasi dan keamanan (draf)", "Riwayat cadangan",
  "Tambah akun Muse", "Salin token"])
  assert.ok(mainSrc.includes(label), label);
assert.doesNotMatch(mainSrc, /Akun Terhubung <span class="badge">Segera/);
assert.match(mainSrc, /APP_VERSION = "0\.9\.31"/);
assert.match(mainSrc, /desktopActiveKey/);
assert.match(cssSrc, /blur\(22px\) saturate\(180%\)/);
assert.match(cssSrc, /#2f6ae6/);
assert.match(cssSrc, /#16b364/);
assert.match(mainSrc, /rail\("broadcast"/);
assert.match(mainSrc, /rail\("skill"/);
assert.match(mainSrc, /Proxy belum aktif/);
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
  "https://github.com/a/b pasang skill ini");
assert.equal(skillRemoveMessage("ponytail", "ponytail"),
  "ponytail ponytail skill ini mohon di hapus");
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

console.log("test-chat-logic: semua lolos");
