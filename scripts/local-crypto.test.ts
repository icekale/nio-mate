import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import crypto from "node:crypto";
import {
  SESSION_KEY_FILE,
  decryptLocal,
  encryptLocal,
  isLegacySessionPayload,
  loadOrCreateLocalKey,
} from "./local-crypto.js";

let dir: string;

before(() => { dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-local-crypto-")); });
after(() => { delete process.env.NIO_DATA_DIR; fs.rmSync(dir, { recursive: true, force: true }); });

test("creates a 32-byte key file with owner-only permissions and reuses it", () => {
  const key = loadOrCreateLocalKey(dir);
  assert.equal(key.length, 32);
  const file = path.join(dir, SESSION_KEY_FILE);
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  const again = loadOrCreateLocalKey(dir);
  assert.ok(key.equals(again));
});

test("round-trips JSON session and produces a versioned envelope", () => {
  const key = loadOrCreateLocalKey(dir);
  const session = JSON.stringify({ token: "abc.def.ghi", profile: "p1", vehicleId: "v1" });
  const encrypted = encryptLocal(session, key);
  const envelope = JSON.parse(encrypted) as Record<string, unknown>;
  assert.equal(envelope.v, 2);
  assert.equal(envelope.alg, "aes-256-gcm");
  assert.ok(!encrypted.includes("abc.def.ghi"));
  assert.equal(decryptLocal(encrypted, key), session);
});

test("does not decrypt with another key and rejects tampered ciphertext", () => {
  const key = loadOrCreateLocalKey(dir);
  const encrypted = encryptLocal("secret", key);
  const other = crypto.randomBytes(32);
  assert.equal(decryptLocal(encrypted, other), null);
  const envelope = JSON.parse(encrypted) as { data: string };
  const tampered = JSON.stringify({ ...envelope, data: Buffer.from("tampered").toString("base64") });
  assert.equal(decryptLocal(tampered, key), null);
});

test("detects legacy keychain ciphertext and invalid payloads", () => {
  assert.equal(isLegacySessionPayload("djEwWand5rqpRBJDlhyBv"), true);
  assert.equal(isLegacySessionPayload("not json"), true);
  const key = loadOrCreateLocalKey(dir);
  assert.equal(isLegacySessionPayload(encryptLocal("{}", key)), false);
  assert.equal(decryptLocal("djEwWand5rqpRBJDlhyBv", key), null);
});
