import assert from "node:assert/strict";
import { accountLabel, errorCode, errorText, quotaSyncMessage, greeting } from "../src/chat_logic.ts";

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
assert.equal(errorCode("apa pun", true), "MH-PARSIAL-01");
assert.equal(errorCode("apa pun"), "MH-KIRIM-01");
assert.match(errorText("MH-BALAS-01"), /menyinkronkan/);

// Sinkron kuota: sukses/sebagian/gagal/kosong tidak kontradiktif.
assert.equal(quotaSyncMessage(1, 1), "Kuota disinkronkan.");
assert.match(quotaSyncMessage(2, 1), /sebagian/);
assert.match(quotaSyncMessage(1, 0), /MH-KUOTA-01/);
assert.match(quotaSyncMessage(0, 0), /MH-KUOTA-01/);

// Sapaan generik, nama hanya bila diatur pengguna.
assert.equal(greeting(), "Halo");
assert.equal(greeting("  "), "Halo");
assert.equal(greeting("  Budi  Santoso "), "Halo, Budi Santoso");

console.log("test-chat-logic: semua lolos");
