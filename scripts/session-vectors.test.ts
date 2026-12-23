import assert from "node:assert/strict";
import crypto, { createCipheriv, createDecipheriv, createHash, createHmac } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { type TestContext } from "node:test";
import {
  SESSION_KEY_FILE,
  decryptLocal,
  encryptLocal,
  isLegacySessionPayload,
  loadOrCreateLocalKey,
} from "./local-crypto.js";
import { NioSession, parseWebLogin, type SavedLogin, type WebLogin } from "./nio-session.js";

interface SiteStateFixture {
  cookies: unknown[];
  origins: unknown[];
}

interface SiteLoginFixture {
  login: WebLogin;
  state: SiteStateFixture;
}

interface SavedAccountFixture {
  login: SavedLogin;
  state: SiteStateFixture;
  checkedAt: number | null;
  rotatedAt: number | null;
  extendedAt: number | null;
  nextAt: number;
  result: "initial" | "rotated" | "extended" | "unchanged" | "retry" | "reauth";
}

interface AccountStoreLike {
  read(): unknown;
  write(account: unknown): void;
}

interface AccountModule {
  vehicleKey(login: SavedLogin, id: string): string;
  garage(login: SavedLogin): Array<{ key: string; name: string; model?: string; selected: boolean }>;
  signedIn(site: SiteLoginFixture, now: number): SavedAccountFixture;
}

interface StorageModule {
  AccountStore: new (file: string, keyFile: string) => AccountStoreLike;
}

// 动态导入 apps/session 的模块，避免根 tsconfig 因 apps/session/storage.ts 的
// playwright-core 类型依赖而无法通过 typecheck；测试仍直接执行生产实现。
const { AccountStore } = (await import(
  new URL("../apps/session/storage.ts", import.meta.url).href
)) as StorageModule;
const { garage, signedIn, vehicleKey } = (await import(
  new URL("../apps/session/account.ts", import.meta.url).href
)) as AccountModule;

interface WebLoginCase {
  name: string;
  value: string;
  cookieExpiry: number | null;
  expected: WebLogin | null;
}

interface SessionVectors {
  meta: { notes: string[] };
  key: { bytes: number; base64: string; hex: string };
  electron: {
    algorithm: string;
    aad: null;
    ivBytes: number;
    tagBytes: number;
    vector: {
      iv: string;
      tag: string;
      data: string;
      plaintext: string;
      envelope: { v: number; alg: string; iv: string; tag: string; data: string };
      envelopeJson: string;
      hex: { iv: string; tag: string; data: string };
    };
  };
  docker: {
    algorithm: string;
    aad: null;
    ivBytes: number;
    tagBytes: number;
    headerBytes: number;
    vector: {
      iv: string;
      tag: string;
      ciphertext: string;
      plaintext: string;
      expected: { probe: string; n: number };
      raw: string;
      hex: { iv: string; tag: string; ciphertext: string; raw: string };
    };
  };
  profile: {
    rule: string;
    length: number;
    cases: Array<{ userId: string; profile: string }>;
  };
  vehicleKey: {
    rule: string;
    length: number;
    cases: Array<{ profile: string; vehicleId: string; key: string }>;
  };
  parseWebLogin: WebLoginCase[];
  dashAuth: { algorithm: string; secret: string; message: string; hex: string };
  dashView: { rule: string; length: number; pattern: string; sample: string };
  cookies: {
    dash_auth: { httpOnly: boolean; sameSite: string; path: string; maxAgeSec: number; setCookie: string };
    dash_view: { httpOnly: boolean; sameSite: string; path: string; maxAgeSec: number; setCookie: string };
    authFailureLimit: number;
    authFailureWindowMs: number;
    authRequestBodyMaxBytes: number;
  };
  shapes: {
    loginDevice: { deviceId: string; terminal: string };
    savedLogin: SavedLogin;
    savedAccount: SavedAccountFixture;
  };
  keyMatrix: Array<{
    hasCiphertext: boolean;
    keyState: string;
    target: string;
    currentDesktop: string;
    currentDocker: string;
  }>;
}

const vectors = JSON.parse(
  fs.readFileSync(new URL("../fixtures/session/vectors.json", import.meta.url), "utf8"),
) as SessionVectors;

function tempDir(t: TestContext, prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("Electron v2 vector decrypts with the vector key and fixed-IV encryption reproduces it", () => {
  const key = Buffer.from(vectors.key.hex, "hex");
  assert.equal(key.length, 32);
  assert.equal(vectors.key.bytes, 32);
  assert.equal(key.toString("base64"), vectors.key.base64);
  assert.equal(Buffer.from(vectors.key.base64, "base64").toString("hex"), vectors.key.hex);

  const { electron } = vectors;
  const vector = electron.vector;
  assert.equal(vector.envelope.v, 2);
  assert.equal(vector.envelope.alg, electron.algorithm);
  assert.equal(JSON.stringify(vector.envelope), vector.envelopeJson);
  assert.equal(decryptLocal(vector.envelopeJson, key), vector.plaintext);

  const iv = Buffer.from(vector.hex.iv, "hex");
  assert.equal(iv.length, electron.ivBytes);
  assert.equal(iv.toString("base64"), vector.iv);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  const encrypted = Buffer.concat([cipher.update(vector.plaintext, "utf8"), cipher.final()]);
  const tag = cipher.getAuthTag();
  assert.equal(tag.length, electron.tagBytes);
  assert.equal(tag.toString("base64"), vector.tag);
  assert.equal(tag.toString("hex"), vector.hex.tag);
  assert.equal(encrypted.toString("base64"), vector.data);
  assert.equal(encrypted.toString("hex"), vector.hex.data);

  const rebuilt = JSON.stringify({
    v: 2,
    alg: "aes-256-gcm",
    iv: vector.iv,
    tag: tag.toString("base64"),
    data: encrypted.toString("base64"),
  });
  assert.equal(rebuilt, vector.envelopeJson);
  assert.equal(isLegacySessionPayload(vector.envelopeJson), false);
  assert.equal(isLegacySessionPayload("djEwWand5rqpRBJDlhyBv"), true);

  // Wrong key, wrong key length, version/algorithm mismatch and tampering all fail closed.
  assert.equal(decryptLocal(vector.envelopeJson, Buffer.alloc(32, 0xff)), null);
  assert.equal(decryptLocal(vector.envelopeJson, Buffer.alloc(16)), null);
  assert.equal(decryptLocal(JSON.stringify({ ...vector.envelope, v: 3 }), key), null);
  assert.equal(decryptLocal(JSON.stringify({ ...vector.envelope, alg: "aes-128-gcm" }), key), null);

  const tamperedTag = Buffer.from(vector.tag, "base64");
  tamperedTag[0] ^= 1;
  assert.equal(decryptLocal(JSON.stringify({ ...vector.envelope, tag: tamperedTag.toString("base64") }), key), null);
  const tamperedData = Buffer.from(vector.data, "base64");
  tamperedData[0] ^= 1;
  assert.equal(decryptLocal(JSON.stringify({ ...vector.envelope, data: tamperedData.toString("base64") }), key), null);
  assert.equal(decryptLocal(JSON.stringify({ ...vector.envelope, data: undefined }), key), null);
  assert.equal(decryptLocal("not json", key), null);
});

test("production encryptLocal uses a random 12-byte IV and round-trips", () => {
  const key = crypto.randomBytes(32);
  const plaintext = vectors.electron.vector.plaintext;
  const first = encryptLocal(plaintext, key);
  const second = encryptLocal(plaintext, key);
  const envelope = JSON.parse(first) as { v: number; alg: string; iv: string; tag: string; data: string };
  assert.equal(envelope.v, 2);
  assert.equal(envelope.alg, "aes-256-gcm");
  assert.equal(Buffer.from(envelope.iv, "base64").length, 12);
  assert.equal(Buffer.from(envelope.tag, "base64").length, 16);
  assert.notEqual(envelope.iv, (JSON.parse(second) as { iv: string }).iv);
  assert.notEqual(first, second);
  assert.equal(decryptLocal(first, key), plaintext);
  assert.equal(decryptLocal(first, Buffer.alloc(32, 0)), null);
  assert.throws(() => encryptLocal(plaintext, Buffer.alloc(31)), /本地密钥长度无效/);
});

test("Docker raw iv|tag|ciphertext vector decrypts manually and through AccountStore.read", (t) => {
  const key = Buffer.from(vectors.key.base64, "base64");
  const { docker } = vectors;
  const vector = docker.vector;
  const iv = Buffer.from(vector.hex.iv, "hex");
  const tag = Buffer.from(vector.hex.tag, "hex");
  const ciphertext = Buffer.from(vector.hex.ciphertext, "hex");
  assert.equal(iv.length, docker.ivBytes);
  assert.equal(tag.length, docker.tagBytes);
  assert.equal(iv.toString("base64"), vector.iv);
  assert.equal(tag.toString("base64"), vector.tag);
  assert.equal(ciphertext.toString("base64"), vector.ciphertext);

  const raw = Buffer.concat([iv, tag, ciphertext]);
  assert.equal(raw.length, docker.headerBytes + ciphertext.length);
  assert.equal(raw.subarray(0, 12).toString("hex"), vector.hex.iv);
  assert.equal(raw.subarray(12, 28).toString("hex"), vector.hex.tag);
  assert.equal(raw.subarray(28).toString("base64"), vector.ciphertext);
  assert.equal(raw.toString("base64"), vector.raw);
  assert.equal(raw.toString("hex"), vector.hex.raw);

  const decipher = createDecipheriv("aes-256-gcm", key, raw.subarray(0, 12));
  decipher.setAuthTag(raw.subarray(12, 28));
  const plain = Buffer.concat([decipher.update(raw.subarray(28)), decipher.final()]).toString("utf8");
  assert.equal(plain, vector.plaintext);
  assert.deepEqual(JSON.parse(plain), vector.expected);

  const dir = tempDir(t, "nio-docker-vector-");
  const file = path.join(dir, "session.enc");
  const keyFile = path.join(dir, "session.key");
  fs.writeFileSync(keyFile, key, { mode: 0o600 });
  fs.writeFileSync(file, raw, { mode: 0o600 });
  const store = new AccountStore(file, keyFile);
  assert.deepEqual(store.read(), vector.expected);

  const tampered = Buffer.from(raw);
  tampered[30] ^= 1;
  fs.writeFileSync(file, tampered);
  assert.throws(() => store.read());
});

test("AccountStore key matrix never regenerates over existing ciphertext and writes 0600 atomically", (t) => {
  const { docker, key: keyFixture, shapes } = vectors;
  const raw = Buffer.from(docker.vector.raw, "base64");
  const dir = tempDir(t, "nio-docker-keymatrix-");
  const file = path.join(dir, "session.enc");
  const keyFile = path.join(dir, "session.key");

  // Ciphertext present + key missing -> error, no key file created, ciphertext untouched.
  fs.writeFileSync(file, raw);
  assert.throws(() => new AccountStore(file, keyFile));
  assert.equal(fs.existsSync(keyFile), false);
  assert.deepEqual(fs.readFileSync(file), raw);

  // Ciphertext present + corrupt key length -> error, key file and ciphertext preserved.
  fs.writeFileSync(keyFile, Buffer.alloc(31, 7));
  assert.throws(() => new AccountStore(file, keyFile), /无效的会话密钥/);
  assert.equal(fs.readFileSync(keyFile).length, 31);
  assert.deepEqual(fs.readFileSync(file), raw);

  // No ciphertext + no key -> generate a raw 32-byte 0600 key.
  const fresh = tempDir(t, "nio-docker-fresh-");
  const freshFile = path.join(fresh, "session.enc");
  const freshKey = path.join(fresh, "session.key");
  new AccountStore(freshFile, freshKey);
  assert.equal(fs.readFileSync(freshKey).length, 32);
  assert.equal(fs.statSync(freshKey).mode & 0o777, 0o600);
  assert.equal(fs.existsSync(freshFile), false);

  // Write uses temp file + rename with 0600, read returns the same SavedAccount, null deletes it.
  fs.writeFileSync(keyFile, Buffer.from(keyFixture.hex, "hex"), { mode: 0o600 });
  const store = new AccountStore(file, keyFile);
  const account = shapes.savedAccount;
  store.write(account);
  assert.equal(fs.statSync(file).mode & 0o777, 0o600);
  assert.equal(fs.existsSync(file + ".tmp"), false);
  const body = fs.readFileSync(file);
  assert.equal(body.subarray(0, 12).length, 12);
  assert.equal(body.includes(Buffer.from(account.login.token)), false);
  assert.deepEqual(store.read(), account);
  store.write(null);
  assert.equal(fs.existsSync(file), false);
});

test("profile, vehicleKey and saved shapes follow the frozen derivation", () => {
  const validProfile = /^[0-9a-f]{24}$/;
  for (const item of vectors.profile.cases) {
    assert.equal(
      createHash("sha256").update(item.userId).digest("hex").slice(0, 24),
      item.profile,
    );
    assert.match(item.profile, validProfile);
    const session = new NioSession(async () => null, () => {});
    session.connect({ token: vectors.shapes.savedLogin.token, expiresAt: vectors.shapes.savedLogin.expiresAt, userId: item.userId });
    assert.equal(session.login?.profile, item.profile);
    assert.match(session.login?.deviceId ?? "", /^[0-9a-f]{32}$/);
    assert.deepEqual(session.login?.cars, []);
    assert.equal(session.login?.vehicleId, null);
    assert.equal(session.login?.lastRenewedAt, null);
  }

  const sampleLogin = vectors.shapes.savedLogin;
  for (const item of vectors.vehicleKey.cases) {
    assert.equal(
      createHash("sha256").update(item.profile + ":" + item.vehicleId).digest("hex").slice(0, 24),
      item.key,
    );
    assert.match(item.key, validProfile);
    assert.equal(vehicleKey({ ...sampleLogin, profile: item.profile }, item.vehicleId), item.key);
  }
  assert.notEqual(
    vehicleKey({ ...sampleLogin, profile: vectors.profile.cases[0].profile }, "vehicle-1"),
    vehicleKey({ ...sampleLogin, profile: vectors.profile.cases[0].profile }, "vehicle-2"),
  );
  assert.deepEqual(garage(sampleLogin), [
    { key: vectors.vehicleKey.cases[0].key, name: "ET5", model: "ET5", selected: true },
  ]);

  // Empty userId falls back to a random UUID profile instead of hashing an empty string.
  const anonymous = new NioSession(async () => null, () => {});
  anonymous.connect({ token: "anonymous-token-0123456789", expiresAt: null, userId: "" });
  assert.match(
    anonymous.login?.profile ?? "",
    /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/,
  );
  assert.equal(anonymous.login?.profile.length, 36);

  // login-device.json shape and savedAccount shape frozen by the fixture.
  const device = vectors.shapes.loginDevice;
  assert.match(device.deviceId, /^[a-z0-9]{4}-[a-z0-9]{23}$/);
  assert.equal(typeof device.terminal, "string");
  assert.deepEqual(JSON.parse(device.terminal), { name: "otherH5", model: "other" });
  assert.deepEqual(Object.keys(sampleLogin).sort(), [
    "cars", "deviceId", "expiresAt", "lastRenewedAt", "partition", "profile", "token", "userId", "vehicleId",
  ]);
  const sampleAccount = vectors.shapes.savedAccount;
  assert.deepEqual(Object.keys(sampleAccount).sort(), [
    "checkedAt", "extendedAt", "login", "nextAt", "result", "rotatedAt", "state",
  ]);
  assert.ok(["initial", "rotated", "extended", "unchanged", "retry", "reauth"].includes(sampleAccount.result));
  assert.deepEqual(sampleAccount.state, { cookies: [], origins: [] });

  const site: SiteLoginFixture = {
    login: { token: "site-token-0123456789", expiresAt: 1900000000000, userId: "user-1" },
    state: { cookies: [], origins: [] },
  };
  const initial = signedIn(site, 1800000000000);
  assert.equal(initial.result, "initial");
  assert.equal(initial.checkedAt, null);
  assert.equal(initial.rotatedAt, null);
  assert.equal(initial.extendedAt, null);
  assert.equal(initial.nextAt, 1900000000000 - 10 * 60_000);
  assert.equal(initial.login.profile, vectors.profile.cases[0].profile);
  assert.deepEqual(initial.state, site.state);
});

test("parseWebLogin matches every frozen Cookie case", () => {
  for (const item of vectors.parseWebLogin) {
    assert.deepEqual(
      parseWebLogin(item.value, item.cookieExpiry ?? undefined),
      item.expected,
      item.name,
    );
  }
});

test("parseWebLogin token regex boundaries and fallback fields", () => {
  const wrap = (token: string) => JSON.stringify({ access_token: token });
  const min = "a".repeat(16);
  assert.deepEqual(parseWebLogin(wrap(min)), { token: min, expiresAt: null, userId: "" });
  assert.equal(parseWebLogin(wrap("a".repeat(15))), null);
  const max = "a".repeat(8192);
  assert.equal(parseWebLogin(wrap(max))?.token, max);
  assert.equal(parseWebLogin(wrap("a".repeat(8193))), null);
  const padded = min + "==";
  assert.equal(parseWebLogin(wrap(padded))?.token, padded);
  assert.equal(parseWebLogin(wrap(min + "===")), null);
  assert.equal(parseWebLogin(wrap(min + "=b")), null);
  assert.equal(parseWebLogin(wrap(min + "@")), null);
  assert.equal(parseWebLogin(wrap(min + " ")), null);
  // Numeric-string expiry is accepted by Number(); user_id null falls through to userId and account_id.
  const fallback = parseWebLogin(JSON.stringify({
    access_token: min,
    user_id: null,
    userId: "camel-user",
    account_id: "snake-user",
    expires_at: "1900000000",
  }));
  assert.deepEqual(fallback, { token: min, expiresAt: 1900000000000, userId: "camel-user" });
});

test("dash_auth HMAC vector, dash_view shape and cookie constants match session server", () => {
  const { dashAuth, dashView, cookies } = vectors;
  const digest = createHmac("sha256", dashAuth.secret).update(dashAuth.message).digest("hex");
  assert.equal(digest, dashAuth.hex);
  assert.equal(dashAuth.algorithm, "HMAC-SHA256");
  assert.match(digest, /^[0-9a-f]{64}$/);

  assert.equal(dashView.sample.length, dashView.length);
  assert.match(dashView.sample, new RegExp(dashView.pattern));
  assert.equal(dashView.length, 64);

  assert.equal(cookies.dash_auth.httpOnly, true);
  assert.equal(cookies.dash_auth.sameSite, "Lax");
  assert.equal(cookies.dash_auth.path, "/");
  assert.equal(cookies.dash_auth.maxAgeSec, 30 * 24 * 60 * 60);
  assert.equal(cookies.dash_view.httpOnly, true);
  assert.equal(cookies.dash_view.sameSite, "Strict");
  assert.equal(cookies.dash_view.maxAgeSec, 300);
  assert.equal(cookies.authFailureLimit, 10);
  assert.equal(cookies.authFailureWindowMs, 10 * 60_000);
  assert.equal(cookies.authRequestBodyMaxBytes, 4096);

  // Pin the exact derivation and cookie attributes in apps/session/server.ts.
  const server = fs.readFileSync(new URL("../apps/session/server.ts", import.meta.url), "utf8");
  assert.ok(server.includes("createHmac('sha256', webPassword).update('nio-mate-web-auth-v1').digest('hex')"));
  assert.ok(server.includes("'dash_auth=' + authToken() + '; HttpOnly; SameSite=Lax; Path=/; Max-Age=2592000'"));
  assert.ok(server.includes("'dash_view=' + owner + '; HttpOnly; SameSite=Strict; Path=/; Max-Age=300'"));
  assert.ok(server.includes("randomBytes(32).toString('hex')"));
  assert.ok(server.includes("process.umask(0o077)"));
});

test("desktop local key creation, migration order and key matrix notes are pinned", (t) => {
  const dir = tempDir(t, "nio-desktop-key-");
  const key = loadOrCreateLocalKey(dir);
  assert.equal(key.length, 32);
  const keyFile = path.join(dir, SESSION_KEY_FILE);
  assert.equal(fs.statSync(keyFile).mode & 0o777, 0o600);
  assert.equal(fs.readFileSync(keyFile, "utf8"), key.toString("base64"));
  const encrypted = encryptLocal(vectors.electron.vector.plaintext, key);
  assert.equal(decryptLocal(encrypted, key), vectors.electron.vector.plaintext);
  assert.equal(decryptLocal(encrypted, Buffer.alloc(32, 0)), null);

  const matrix = vectors.keyMatrix.map(row => `${row.hasCiphertext}/${row.keyState}`);
  for (const state of [ "false/missing", "true/missing", "true/corrupt_or_wrong_length", "false/valid", "true/valid" ]) {
    assert.ok(matrix.includes(state), `missing key matrix row ${state}`);
  }
  assert.ok(vectors.meta.notes.some(note => note.includes("loadOrCreateLocalKey")));

  const main = fs.readFileSync(new URL("../electron/main.ts", import.meta.url), "utf8");
  assert.ok(main.includes("migrateLegacyUserData(userData)"));
  assert.ok(main.includes("NIO_SKIP_LEGACY_MIGRATION"));
  for (const name of ["nio-session.enc", "session.key", "login-device.json"]) {
    assert.ok(main.includes(`"${name}"`), `missing legacy migration entry ${name}`);
  }
  const account = fs.readFileSync(new URL("../electron/nio-account.ts", import.meta.url), "utf8");
  assert.ok(account.includes('path.join(opts.userData, "nio-session.enc")'));
  assert.ok(account.includes('path.join(opts.userData, "login-device.json")'));
  assert.ok(account.includes("loadOrCreateLocalKey(opts.userData)"));
});
