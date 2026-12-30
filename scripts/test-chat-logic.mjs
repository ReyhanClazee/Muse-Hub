import assert from "node:assert/strict";
import {
  accountLabel, errorCode, errorText, quotaSyncMessage, greeting,
  clampPercent, quotaSummary, tickState, workingLabel, roundProgress,
  ALL_TARGET, AUTO_TARGET, groupTargetPayload, workflowLabel, attachmentError,
  modeHint, findKnownMention, stripKnownMentions, isNewerSnapshot,
  applyGroupMessagePatch, applyStreamText, mergePatchedMessages,
  isSuperseded, senderUuidOf, submissionFingerprint, drainQueueLoop,
  quotaAgeLabel, quotaFreshness, quotaSyncTimeoutMs,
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

console.log("test-chat-logic: semua lolos");
