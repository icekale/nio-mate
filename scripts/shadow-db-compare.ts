/**
 * 脱敏数据库副本的双端一致性比对：在临时副本上以 TS oracle 查询固定输出集合，
 * 与 Rust `db-snapshot` 生成的快照做规范化比较（同一容差 / volatile 规则）。
 *
 * 用法：
 *   cargo run -q -p nio-shadow --bin db-snapshot -- <copy.db> <profile> <vehicleId> /tmp/rust-db.json
 *   tsx scripts/shadow-db-compare.ts --db <copy.db> --profile <profile> --vehicle-id <vehicleId> --actual /tmp/rust-db.json
 *
 * 只读取临时副本；不会修改传入的数据库文件。
 */
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { compareSnapshots } from "./shadow-compare.js";
import {
  analyticsSummary,
  queryAnalyticsDb,
  readCheckinHistory,
  readRecentOrders,
} from "./analytics-store.js";
import {
  listEnergySessions,
  listGeofences,
  summarizeEnergy,
} from "./energy-log.js";
import {
  listDrives,
  listSoftwareUpdates,
  listVehicleStates,
  readCarSettings,
  readGlobalSettings,
} from "./vehicle-log.js";

interface CliArgs {
  db: string;
  profile: string;
  vehicleId: string;
  actual: string;
}

function parseArgs(argv: string[]): CliArgs {
  const values: Record<string, string> = {};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--db" || arg === "--profile" || arg === "--vehicle-id" || arg === "--actual") {
      const value = argv[++i];
      if (!value) throw new Error(`${arg} 缺少值`);
      values[arg] = value;
    } else {
      throw new Error(`未知参数: ${arg}`);
    }
  }
  if (!values["--db"] || !values["--profile"] || !values["--vehicle-id"] || !values["--actual"]) {
    throw new Error(
      "用法: tsx scripts/shadow-db-compare.ts --db <copy.db> --profile <p> --vehicle-id <v> --actual <rust.json>",
    );
  }
  return {
    db: values["--db"],
    profile: values["--profile"],
    vehicleId: values["--vehicle-id"],
    actual: values["--actual"],
  };
}

function readBackfillState(profile: string, vehicleId: string): unknown {
  return queryAnalyticsDb((db) => {
    const row = db.prepare(`SELECT positions_count, positions_max_at, orders_count, orders_max_updated, checked_at
      FROM energy_backfill_state WHERE profile = ? AND vehicle_id = ?`).get(profile, vehicleId);
    if (!row) return null;
    const numOrNull = (value: unknown): number | null =>
      value === null || value === undefined ? null : Number(value);
    return {
      profile,
      vehicleId,
      positionsCount: Number(row.positions_count ?? 0),
      positionsMaxAt: numOrNull(row.positions_max_at),
      ordersCount: Number(row.orders_count ?? 0),
      ordersMaxUpdated: numOrNull(row.orders_max_updated),
      checkedAt: Number(row.checked_at),
    };
  }, null, "shadow-db-backfill");
}

async function main(argv: string[]): Promise<number> {
  const args = parseArgs(argv);
  const source = path.resolve(args.db);
  const sourceDb = fs.statSync(source).isDirectory() ? path.join(source, "nio-mate.db") : source;
  if (!fs.existsSync(sourceDb)) throw new Error(`找不到数据库: ${sourceDb}`);

  const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-shadow-db-"));
  const dataDir = path.join(workDir, "data");
  fs.mkdirSync(dataDir, { recursive: true });
  const targetDb = path.join(dataDir, "nio-mate.db");
  fs.copyFileSync(sourceDb, targetDb);
  for (const suffix of ["-wal", "-shm"]) {
    if (fs.existsSync(sourceDb + suffix)) fs.copyFileSync(sourceDb + suffix, targetDb + suffix);
  }
  process.env.NIO_DATA_DIR = dataDir;
  process.env.TZ = "Asia/Shanghai";

  try {
    const scope = { profile: args.profile, vehicleId: args.vehicleId };
    const tsSnapshot = {
      scenario: "db-snapshot",
      tz: "Asia/Shanghai",
      now: 0,
      outputs: {
        drives: listDrives(scope.profile, scope.vehicleId),
        states: listVehicleStates(scope.profile, scope.vehicleId),
        updates: listSoftwareUpdates(scope.profile, scope.vehicleId),
        energySessions: listEnergySessions(scope),
        energySummary: summarizeEnergy(scope),
        geofences: listGeofences(scope),
        backfillState: readBackfillState(scope.profile, scope.vehicleId),
        analyticsSummary: analyticsSummary(scope.profile),
        checkins: readCheckinHistory(scope.profile),
        orders: readRecentOrders(scope.profile),
        carSettings: readCarSettings(scope.profile, scope.vehicleId),
        globalSettings: readGlobalSettings(),
      },
    };
    const actual = JSON.parse(fs.readFileSync(args.actual, "utf8")) as unknown;
    const result = compareSnapshots(tsSnapshot, actual);
    if (result.equal) {
      console.log(`shadow db compare OK: ${scope.profile}/${scope.vehicleId}`);
      return 0;
    }
    console.log(JSON.stringify(result.diffs, null, 2));
    return 1;
  } finally {
    try {
      fs.rmSync(workDir, { recursive: true, force: true });
    } catch {
      /* ignore */
    }
  }
}

main(process.argv.slice(2)).then(
  (code) => process.exit(code),
  (err) => {
    console.error(err instanceof Error ? err.message : String(err));
    process.exit(2);
  },
);
