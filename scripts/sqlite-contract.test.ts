import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import test, { after } from "node:test";
import { fileURLToPath } from "node:url";
import {
  analyticsSummary,
  readCheckinHistory,
  recordCheckinHistory,
} from "./analytics-store.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dirs: string[] = [];

const EXPECTED_TABLES = [
  "car_settings",
  "checkin_records",
  "drives",
  "energy_backfill_state",
  "energy_samples",
  "energy_sessions",
  "geofences",
  "global_settings",
  "notifications",
  "orders",
  "positions",
  "software_updates",
  "vehicle_daily",
  "vehicle_snapshots",
  "vehicle_states",
];

const EXPECTED_INDEXES = [
  "drives_scope_time",
  "energy_samples_scope_time",
  "energy_sessions_order_no",
  "energy_sessions_scope_kind_time",
  "energy_sessions_scope_time",
  "geofences_scope_name",
  "software_updates_scope_time",
  "vehicle_states_scope_time",
];

function tempDir(prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  dirs.push(dir);
  return dir;
}

function pragmaRow(file: string, pragma: string): Record<string, unknown> {
  const db = new DatabaseSync(file);
  try {
    return db.prepare(`PRAGMA ${pragma}`).get() as Record<string, unknown>;
  } finally {
    db.close();
  }
}

function userVersion(file: string): number {
  return Number(pragmaRow(file, "user_version").user_version ?? 0);
}

function journalMode(file: string): string {
  return String(pragmaRow(file, "journal_mode").journal_mode ?? "");
}

function listSchemaObjects(file: string, type: "table" | "index"): string[] {
  const db = new DatabaseSync(file);
  try {
    const rows = db.prepare(
      `SELECT name FROM sqlite_master WHERE type = ? AND name NOT LIKE 'sqlite_%' ORDER BY name`,
    ).all(type) as Array<{ name: string }>;
    return rows.map((row) => row.name);
  } finally {
    db.close();
  }
}

/** 用另一个临时目录迫使 analytics-store 释放连接，下次访问原目录时重新 open()。 */
function reopenFresh(dir: string): void {
  const other = tempDir("nio-contract-reopen-");
  process.env.NIO_DATA_DIR = other;
  analyticsSummary("__reopen_probe__");
  process.env.NIO_DATA_DIR = dir;
}

/** 预置一个只含部分旧表的 v0 数据库，并写入一行历史数据。 */
function seedPartialV0(file: string): void {
  const db = new DatabaseSync(file);
  try {
    db.exec(`
      CREATE TABLE checkin_records (
        profile TEXT NOT NULL, day TEXT NOT NULL, checked_in INTEGER NOT NULL,
        continuous_days INTEGER, source TEXT, at INTEGER,
        PRIMARY KEY (profile, day)
      );
      CREATE TABLE orders (
        profile TEXT NOT NULL, order_no TEXT NOT NULL, created_at INTEGER,
        json TEXT NOT NULL, updated_at INTEGER,
        PRIMARY KEY (profile, order_no)
      );
      INSERT INTO checkin_records (profile, day, checked_in, continuous_days, source, at)
        VALUES ('p-old', '2025-12-31', 1, 7, 'legacy_api', 1700000000000);
      INSERT INTO orders (profile, order_no, created_at, json, updated_at)
        VALUES ('p-old', 'OLD1', 1700000000000, '{"orderNo":"OLD1"}', 1700000000001);
    `);
  } finally {
    db.close();
  }
}

function assertLegacyRows(file: string): void {
  const db = new DatabaseSync(file);
  try {
    const checkin = db.prepare(
      `SELECT day, checked_in, continuous_days, source, at FROM checkin_records WHERE profile = 'p-old'`,
    ).get() as Record<string, unknown> | undefined;
    assert.ok(checkin);
    assert.equal(checkin.day, "2025-12-31");
    assert.equal(Number(checkin.checked_in), 1);
    assert.equal(Number(checkin.continuous_days), 7);
    assert.equal(checkin.source, "legacy_api");
    assert.equal(Number(checkin.at), 1700000000000);
    const order = db.prepare(
      `SELECT created_at, json, updated_at FROM orders WHERE profile = 'p-old' AND order_no = 'OLD1'`,
    ).get() as Record<string, unknown> | undefined;
    assert.ok(order);
    assert.equal(Number(order.created_at), 1700000000000);
    assert.equal(order.json, '{"orderNo":"OLD1"}');
    assert.equal(Number(order.updated_at), 1700000000001);
  } finally {
    db.close();
  }
}

after(() => {
  delete process.env.NIO_DATA_DIR;
  for (const dir of dirs) fs.rmSync(dir, { recursive: true, force: true });
});

test("fresh database is stamped user_version 1 with the 15 frozen tables and indexes", () => {
  const dir = tempDir("nio-contract-fresh-");
  process.env.NIO_DATA_DIR = dir;
  recordCheckinHistory({
    profile: "p-fresh", day: "2026-01-01", checkedIn: true, continuousDays: 1, source: "test", at: 1,
  });

  const file = path.join(dir, "nio-mate.db");
  assert.ok(fs.existsSync(file));
  assert.equal(userVersion(file), 1);
  assert.equal(journalMode(file), "wal");
  assert.deepEqual(listSchemaObjects(file, "table"), EXPECTED_TABLES);
  assert.deepEqual(listSchemaObjects(file, "index"), EXPECTED_INDEXES);
});

test("pre-created v0 database with partial tables upgrades idempotently and preserves rows", () => {
  const dir = tempDir("nio-contract-v0-");
  const file = path.join(dir, "nio-mate.db");
  seedPartialV0(file);
  assert.equal(userVersion(file), 0);

  process.env.NIO_DATA_DIR = dir;
  const summary = analyticsSummary("p-old");
  assert.equal(summary.checkinDays, 1);
  assert.equal(summary.checkedInDays, 1);
  assert.equal(summary.lastCheckinDay, "2025-12-31");
  assert.equal(summary.orders, 1);

  assert.equal(userVersion(file), 1);
  assert.deepEqual(listSchemaObjects(file, "table"), EXPECTED_TABLES);
  assertLegacyRows(file);

  // 重新打开同一个库：版本保持 1，旧数据不丢。
  reopenFresh(dir);
  const history = readCheckinHistory("p-old");
  assert.equal(history.length, 1);
  assert.equal(history[0].day, "2025-12-31");
  assert.equal(history[0].checkedIn, true);
  assert.equal(history[0].continuousDays, 7);
  assert.equal(userVersion(file), 1);
  assert.deepEqual(listSchemaObjects(file, "table"), EXPECTED_TABLES);
  assertLegacyRows(file);
});

test("legacy nio-dash.db is copied to nio-mate.db and stamped user_version 1", () => {
  const dir = tempDir("nio-contract-legacy-");
  const legacy = path.join(dir, "nio-dash.db");
  const next = path.join(dir, "nio-mate.db");
  seedPartialV0(legacy);
  assert.equal(fs.existsSync(next), false);
  assert.equal(userVersion(legacy), 0);

  process.env.NIO_DATA_DIR = dir;
  const summary = analyticsSummary("p-old");
  assert.equal(summary.checkinDays, 1);
  assert.equal(summary.orders, 1);

  assert.ok(fs.existsSync(next));
  assert.equal(userVersion(next), 1);
  assert.deepEqual(listSchemaObjects(next, "table"), EXPECTED_TABLES);
  assertLegacyRows(next);
  // legacy 文件只作为复制来源，不被修改。
  assert.ok(fs.existsSync(legacy));
  assert.equal(userVersion(legacy), 0);
  assertLegacyRows(legacy);
});

test("connection pragmas are observable: journal_mode=wal and busy_timeout waits on a lock", async () => {
  const dir = tempDir("nio-contract-pragma-");
  const file = path.join(dir, "nio-mate.db");
  process.env.NIO_DATA_DIR = dir;
  analyticsSummary("p-pragma");
  assert.equal(journalMode(file), "wal");

  // 另一个进程持有写锁 300ms：busy_timeout=5000 应等待锁释放后写入成功；
  // 若未设置 busy_timeout，SQLite 会立即返回 SQLITE_BUSY 并被 withDb 吞掉。
  const lockScript = `
import { DatabaseSync } from "node:sqlite";
const db = new DatabaseSync(process.argv[1]);
db.exec("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE;");
process.stdout.write("locked\\n");
setTimeout(() => {
  try { db.exec("ROLLBACK;"); } finally { db.close(); process.exit(0); }
}, 300);
`;
  const child = spawn(process.execPath, ["--input-type=module", "-e", lockScript, file], {
    stdio: ["ignore", "pipe", "ignore"],
  });
  try {
    await new Promise<void>((resolve, reject) => {
      let output = "";
      const timer = setTimeout(() => reject(new Error("等待写锁超时")), 5000);
      child.stdout.on("data", (chunk) => {
        output += String(chunk);
        if (output.includes("locked")) {
          clearTimeout(timer);
          resolve();
        }
      });
      child.once("error", (err) => {
        clearTimeout(timer);
        reject(err);
      });
      child.once("exit", (code) => {
        if (!output.includes("locked")) {
          clearTimeout(timer);
          reject(new Error(`写锁进程提前退出: ${code}`));
        }
      });
    });

    recordCheckinHistory({
      profile: "p-lock", day: "2026-02-01", checkedIn: true, continuousDays: 1, source: "lock_test", at: 42,
    });
    await new Promise<void>((resolve) => {
      if (child.exitCode !== null || child.signalCode !== null) resolve();
      else child.once("exit", () => resolve());
    });
  } finally {
    if (child.exitCode === null && child.signalCode === null) child.kill();
  }

  const history = readCheckinHistory("p-lock");
  assert.equal(history.length, 1);
  assert.equal(history[0].day, "2026-02-01");
  assert.equal(history[0].at, 42);
});

test("newer schema version is never downgraded", () => {
  const dir = tempDir("nio-contract-future-");
  const file = path.join(dir, "nio-mate.db");
  process.env.NIO_DATA_DIR = dir;
  analyticsSummary("p-future");
  assert.equal(userVersion(file), 1);

  const raw = new DatabaseSync(file);
  try {
    raw.exec("PRAGMA user_version = 2");
  } finally {
    raw.close();
  }

  reopenFresh(dir);
  const summary = analyticsSummary("p-future");
  assert.equal(summary.checkinDays, 0);
  assert.equal(userVersion(file), 2);

  recordCheckinHistory({
    profile: "p-future", day: "2026-03-01", checkedIn: true, continuousDays: 1, source: "future", at: 7,
  });
  assert.equal(readCheckinHistory("p-future").length, 1);
  assert.equal(userVersion(file), 2);
});

function normalizeDdl(sql: string): string {
  return sql
    .split(/\r?\n/)
    .map((line) => line.replace(/--.*$/, "").trim())
    .filter((line) => line.length > 0)
    .join("\n");
}

test("frozen DDL document exactly matches the DDL in analytics-store.ts", () => {
  const source = fs.readFileSync(path.join(ROOT, "scripts", "analytics-store.ts"), "utf8");
  const match = source.match(/db\.exec\(`([\s\S]*?)`\);/);
  assert.ok(match, "未在 analytics-store.ts 中找到 DDL 模板字符串");
  const doc = fs.readFileSync(path.join(ROOT, "docs", "contracts", "sqlite.ddl.sql"), "utf8");
  assert.match(doc, /PRAGMA user_version = 1/);
  assert.equal(normalizeDdl(doc), normalizeDdl(match[1]));
});
