/**
 * 影子比对工具（D13）：规范化 / 比较 canonical 快照，并负责以固定环境启动 TS oracle。
 *
 * CLI：
 *   tsx scripts/shadow-compare.ts --scenario <id|dir> [--actual <json>] [--only-outputs <a,b>] [--update]
 *
 * 退出码：0 一致（或 --update 成功）；1 不一致（stdout 打印 JSON diff 数组）；2 参数 / IO 错误。
 */
import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isDirectCliInvocation } from "./cli-main.js";
import type { ShadowSnapshot } from "./shadow-run.js";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SCENARIOS_DIR = path.join(REPO_ROOT, "fixtures", "shadow", "scenarios");
const RUNNER_PATH = path.join(REPO_ROOT, "scripts", "shadow-run.ts");
const PRELOAD_PATH = path.join(REPO_ROOT, "scripts", "shadow-preload.ts");
const SUPPORTED_TZ = "Asia/Shanghai";

export const DEFAULT_FLOAT_TOLERANCE = 0.01;

/**
 * volatile 字段清单：比较前在任意对象层级删除。
 * camelCase 对应 TS 领域记录字段（createdAt / updatedAt / checkedAt），
 * snake_case 对应 SQLite 列名或未来 Rust / 导出快照可能使用的命名。
 * exportedAt 是导出快照可能携带的顶层元数据。
 */
export const VOLATILE_FIELDS = [
  "createdAt",
  "updatedAt",
  "checkedAt",
  "created_at",
  "updated_at",
  "checked_at",
  "exportedAt",
  "exported_at",
] as const;

export interface CompareOptions {
  /** 浮点容差（绝对误差），默认 0.01；必须为非负有限数。 */
  floatTolerance?: number;
  /** 覆盖默认 volatile 字段清单（测试或特殊契约使用）。 */
  volatileFields?: readonly string[];
}

export type DiffReason =
  | "missing-key"
  | "extra-key"
  | "array-length"
  | "type-mismatch"
  | "number-mismatch"
  | "value-mismatch";

export interface DiffEntry {
  path: string;
  expected: unknown;
  actual: unknown;
  reason: DiffReason;
}

export interface CompareResult {
  equal: boolean;
  diffs: DiffEntry[];
}

function compareStrings(a: string, b: string): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

function stableKey(value: unknown): string {
  const text = JSON.stringify(value);
  return text === undefined ? "undefined" : text;
}

function canonicalArraySort(items: unknown[]): unknown[] {
  const sorted = [...items];
  if (sorted.length <= 1) return sorted;

  if (sorted.every((v) => typeof v === "number")) {
    return sorted.sort((a, b) => (a as number) - (b as number));
  }
  if (sorted.every((v) => typeof v === "string")) {
    return sorted.sort((a, b) => compareStrings(a as string, b as string));
  }

  if (sorted.every(isPlainObject)) {
    const objects = sorted as Record<string, unknown>[];
    const byFieldList = (fields: (obj: Record<string, unknown>) => unknown[]): unknown[] =>
      sorted.sort((a, b) => {
        const ka = fields(a as Record<string, unknown>);
        const kb = fields(b as Record<string, unknown>);
        for (let i = 0; i < Math.max(ka.length, kb.length); i++) {
          const va = ka[i];
          const vb = kb[i];
          if (typeof va === "number" && typeof vb === "number") {
            if (va !== vb) return va - vb;
          } else if (typeof va === "string" && typeof vb === "string") {
            const c = compareStrings(va, vb);
            if (c !== 0) return c;
          }
        }
        return compareStrings(stableKey(a), stableKey(b));
      });

    // 顺序即优先级：采样按时间；月度桶按月；带 startAt 的记录；围栏按名称 + id；按 day。
    if (objects.every((o) => typeof o.sampledAt === "number")) {
      return byFieldList((o) => [o.sampledAt]);
    }
    if (objects.every((o) => typeof o.month === "string")) {
      return byFieldList((o) => [o.month]);
    }
    if (objects.every((o) => typeof o.startAt === "number")) {
      return byFieldList((o) => [o.startAt, typeof o.id === "string" ? o.id : ""]);
    }
    if (objects.every((o) => typeof o.name === "string" && typeof o.radiusM === "number")) {
      return byFieldList((o) => [o.name, typeof o.id === "string" ? o.id : ""]);
    }
    if (objects.every((o) => typeof o.day === "string")) {
      return byFieldList((o) => [o.day]);
    }
  }

  return sorted.sort((a, b) => compareStrings(stableKey(a), stableKey(b)));
}

function canonicalValue(value: unknown, volatile: ReadonlySet<string>): unknown {
  if (Array.isArray(value)) {
    return canonicalArraySort(value.map((item) => canonicalValue(item, volatile)));
  }
  if (isPlainObject(value)) {
    const out: Record<string, unknown> = {};
    const keys = Object.keys(value)
      .filter((key) => !volatile.has(key))
      .sort(compareStrings);
    for (const key of keys) {
      const child = value[key];
      if (child === undefined) continue;
      out[key] = canonicalValue(child, volatile);
    }
    return out;
  }
  return value;
}

/**
 * 规范化快照：删除 volatile 字段、对象键按字典序重排、数组按稳定键排序。
 * 不修改入参，返回新对象。
 */
export function canonicalize(snapshot: unknown, options: CompareOptions = {}): unknown {
  const volatile = new Set(options.volatileFields ?? VOLATILE_FIELDS);
  return canonicalValue(snapshot, volatile);
}

/** canonicalize 的别名，便于按“normalize”语义调用。 */
export function normalize(snapshot: unknown, options: CompareOptions = {}): unknown {
  return canonicalize(snapshot, options);
}

function kindOf(value: unknown): string {
  if (value === null) return "null";
  if (Array.isArray(value)) return "array";
  return typeof value;
}

function numbersEqual(expected: number, actual: number, tolerance: number): boolean {
  if (!Number.isFinite(expected) || !Number.isFinite(actual)) return Object.is(expected, actual);
  if (Number.isInteger(expected) && Number.isInteger(actual)) return expected === actual;
  return Math.abs(expected - actual) <= tolerance;
}

function joinPath(base: string, key: string): string {
  return /^[A-Za-z_$][A-Za-z0-9_$]*$/.test(key) ? `${base}.${key}` : `${base}[${JSON.stringify(key)}]`;
}

function compareValues(
  expected: unknown,
  actual: unknown,
  path: string,
  tolerance: number,
  diffs: DiffEntry[],
): void {
  const expectedIsArray = Array.isArray(expected);
  const actualIsArray = Array.isArray(actual);
  if (expectedIsArray || actualIsArray) {
    if (!expectedIsArray || !actualIsArray) {
      diffs.push({ path, expected, actual, reason: "type-mismatch" });
      return;
    }
    if (expected.length !== actual.length) {
      diffs.push({ path: `${path}.length`, expected: expected.length, actual: actual.length, reason: "array-length" });
    }
    const common = Math.min(expected.length, actual.length);
    for (let i = 0; i < common; i++) {
      compareValues(expected[i], actual[i], `${path}[${i}]`, tolerance, diffs);
    }
    return;
  }

  const expectedIsObject = isPlainObject(expected);
  const actualIsObject = isPlainObject(actual);
  if (expectedIsObject || actualIsObject) {
    if (!expectedIsObject || !actualIsObject) {
      diffs.push({ path, expected, actual, reason: "type-mismatch" });
      return;
    }
    const keys = [...new Set([...Object.keys(expected), ...Object.keys(actual)])].sort(compareStrings);
    for (const key of keys) {
      const hasExpected = Object.hasOwn(expected, key);
      const hasActual = Object.hasOwn(actual, key);
      const childPath = joinPath(path, key);
      if (hasExpected && !hasActual) {
        diffs.push({ path: childPath, expected: expected[key], actual: null, reason: "missing-key" });
      } else if (!hasExpected && hasActual) {
        diffs.push({ path: childPath, expected: null, actual: actual[key], reason: "extra-key" });
      } else {
        compareValues(expected[key], actual[key], childPath, tolerance, diffs);
      }
    }
    return;
  }

  if (kindOf(expected) !== kindOf(actual)) {
    diffs.push({ path, expected, actual, reason: "type-mismatch" });
    return;
  }
  if (typeof expected === "number" && typeof actual === "number") {
    if (!numbersEqual(expected, actual, tolerance)) {
      diffs.push({ path, expected, actual, reason: "number-mismatch" });
    }
    return;
  }
  if (expected === actual) return;
  diffs.push({ path, expected, actual, reason: "value-mismatch" });
}

/**
 * 比较 expected 与 actual（先各自 canonicalize，不修改入参）。
 * 返回 equal 与全部差异；数值：整数精确比较，小数按 floatTolerance 容差比较。
 */
export function compareSnapshots(
  expected: unknown,
  actual: unknown,
  options: CompareOptions = {},
): CompareResult {
  const tolerance = options.floatTolerance ?? DEFAULT_FLOAT_TOLERANCE;
  if (typeof tolerance !== "number" || !Number.isFinite(tolerance) || tolerance < 0) {
    throw new RangeError("floatTolerance 必须是非负有限数字");
  }
  const expectedCanonical = canonicalize(expected, options);
  const actualCanonical = canonicalize(actual, options);
  const diffs: DiffEntry[] = [];
  compareValues(expectedCanonical, actualCanonical, "$", tolerance, diffs);
  return { equal: diffs.length === 0, diffs };
}

/**
 * 只保留 `outputs` 中列出的键，用于 Rust 增量实现与 TS 基线做子集比对。
 * 快照中缺失的请求键不会被补值，交给 compareSnapshots 报告 missing-key。
 */
export function selectOutputs(snapshot: unknown, names: readonly string[]): Record<string, unknown> {
  if (!isPlainObject(snapshot) || !isPlainObject(snapshot.outputs)) {
    throw new Error("快照缺少 outputs 对象");
  }
  const selected: Record<string, unknown> = {};
  for (const name of names) {
    if (Object.hasOwn(snapshot.outputs, name)) selected[name] = snapshot.outputs[name];
  }
  return { ...snapshot, outputs: selected };
}

function readJsonObject(filePath: string, label: string): Record<string, unknown> {
  let text: string;
  try {
    text = fs.readFileSync(filePath, "utf8");
  } catch (err) {
    throw new Error(`${label}: 无法读取 ${filePath}: ${err instanceof Error ? err.message : String(err)}`);
  }
  try {
    const parsed: unknown = JSON.parse(text);
    if (!isPlainObject(parsed)) throw new Error("根必须是 JSON 对象");
    return parsed;
  } catch (err) {
    throw new Error(`${label}: 无法解析 JSON ${filePath}: ${err instanceof Error ? err.message : String(err)}`);
  }
}

function spawnRunner(
  manifestPath: string,
  outputPath: string,
  dataDir: string,
  now: number,
  tz: string,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      TZ: tz,
      NIO_SHADOW_NOW: String(now),
      NIO_DATA_DIR: dataDir,
      NIO_PROJECT_ROOT: REPO_ROOT,
    };
    delete env.NIO_SHADOW_PRELOAD;

    const child = spawn(
      process.execPath,
      ["--import", "tsx", "--import", PRELOAD_PATH, RUNNER_PATH, manifestPath, outputPath],
      { cwd: REPO_ROOT, env, stdio: ["ignore", "pipe", "pipe"] },
    );
    let stdout = "";
    let stderr = "";
    child.stdout.setEncoding("utf8");
    child.stderr.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => { stdout += chunk; });
    child.stderr.on("data", (chunk: string) => { stderr += chunk; });
    child.on("error", (err) => reject(new Error(`shadow-run 启动失败: ${err.message}`)));
    child.on("close", (code, signal) => {
      if (code === 0) {
        resolve();
        return;
      }
      const detail = [stderr.trim(), stdout.trim()].filter(Boolean).join("\n");
      reject(new Error(
        `shadow-run 失败（code=${String(code)}, signal=${String(signal)}）${detail ? `\n${detail}` : ""}`,
      ));
    });
  });
}

/**
 * 以固定环境（TZ=Asia/Shanghai、NIO_SHADOW_NOW=manifest.now、预加载 shadow-preload.ts、
 * 独立临时 NIO_DATA_DIR）在子进程运行 TS oracle，返回原始 canonical 快照对象。
 */
export async function runTsScenario(manifestPath: string): Promise<ShadowSnapshot> {
  const resolvedManifest = path.resolve(manifestPath);
  const manifest = readJsonObject(resolvedManifest, "manifest");
  const now = manifest.now;
  if (typeof now !== "number" || !Number.isSafeInteger(now) || now <= 0) {
    throw new Error("manifest.now 必须是正整数毫秒时间戳");
  }
  const tz = manifest.tz;
  if (typeof tz !== "string" || tz !== SUPPORTED_TZ) {
    throw new Error(`manifest.tz 仅支持 ${SUPPORTED_TZ}`);
  }

  const workDir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-shadow-"));
  const dataDir = path.join(workDir, "data");
  const outputPath = path.join(workDir, "snapshot.json");
  try {
    await spawnRunner(resolvedManifest, outputPath, dataDir, now, tz);
    const snapshot = readJsonObject(outputPath, "TS snapshot");
    return snapshot as unknown as ShadowSnapshot;
  } finally {
    try {
      fs.rmSync(workDir, { recursive: true, force: true });
    } catch {
      /* 临时目录清理失败不改变比对结果 */
    }
  }
}

function resolveScenarioDir(input: string): string {
  const candidates = [
    path.resolve(input),
    path.resolve(REPO_ROOT, input),
    path.join(SCENARIOS_DIR, input),
  ];
  for (const candidate of candidates) {
    if (fs.existsSync(path.join(candidate, "manifest.json"))) return candidate;
    if (fs.existsSync(candidate) && path.basename(candidate) === "manifest.json") {
      return path.dirname(candidate);
    }
  }
  throw new Error(`找不到场景 manifest: ${input}`);
}

interface CliArgs {
  scenario: string;
  actual?: string;
  update: boolean;
  onlyOutputs?: string[];
}

function parseOnlyOutputs(raw: string): string[] {
  const names = raw.split(",").map((name) => name.trim()).filter(Boolean);
  if (names.length === 0) throw new Error("--only-outputs 缺少值");
  return [...new Set(names)].sort(compareStrings);
}

function parseCliArgs(argv: string[]): CliArgs {
  let scenario: string | undefined;
  let actual: string | undefined;
  let update = false;
  let onlyOutputs: string[] | undefined;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--scenario") {
      scenario = argv[++i];
      if (!scenario) throw new Error("--scenario 缺少值");
    } else if (arg.startsWith("--scenario=")) {
      scenario = arg.slice("--scenario=".length);
      if (!scenario) throw new Error("--scenario 缺少值");
    } else if (arg === "--actual") {
      actual = argv[++i];
      if (!actual) throw new Error("--actual 缺少值");
    } else if (arg.startsWith("--actual=")) {
      actual = arg.slice("--actual=".length);
      if (!actual) throw new Error("--actual 缺少值");
    } else if (arg === "--only-outputs") {
      onlyOutputs = parseOnlyOutputs(argv[++i] ?? "");
    } else if (arg.startsWith("--only-outputs=")) {
      onlyOutputs = parseOnlyOutputs(arg.slice("--only-outputs=".length));
    } else if (arg === "--update") {
      update = true;
    } else {
      throw new Error(`未知参数: ${arg}`);
    }
  }
  if (!scenario) {
    throw new Error(
      "用法: tsx scripts/shadow-compare.ts --scenario <id|dir> [--actual <json>] [--only-outputs <a,b>] [--update]",
    );
  }
  if (update && actual) throw new Error("--update 不能与 --actual 同时使用");
  if (update && onlyOutputs) throw new Error("--only-outputs 不能与 --update 同时使用");
  return { scenario, actual, update, onlyOutputs };
}

function restrictOutputs(
  expected: Record<string, unknown>,
  actual: Record<string, unknown>,
  onlyOutputs: string[] | undefined,
): { expected: unknown; actual: unknown } {
  if (!onlyOutputs) return { expected, actual };
  const expectedOutputs = isPlainObject(expected.outputs) ? expected.outputs : {};
  const missing = onlyOutputs.filter((name) => !Object.hasOwn(expectedOutputs, name));
  if (missing.length > 0) throw new Error(`expected.json 缺少 outputs: ${missing.join(", ")}`);
  return {
    expected: selectOutputs(expected, onlyOutputs),
    actual: selectOutputs(actual, onlyOutputs),
  };
}

async function runCli(argv: string[]): Promise<number> {
  const args = parseCliArgs(argv);
  const scenarioDir = resolveScenarioDir(args.scenario);
  const scenarioName = path.basename(scenarioDir);
  const manifestPath = path.join(scenarioDir, "manifest.json");
  const expectedPath = path.join(scenarioDir, "expected.json");

  if (args.actual) {
    if (!fs.existsSync(expectedPath)) {
      throw new Error(`缺少 expected.json: ${expectedPath}`);
    }
    const expected = readJsonObject(expectedPath, "expected");
    const actual = readJsonObject(path.resolve(args.actual), "actual");
    const pair = restrictOutputs(expected, actual, args.onlyOutputs);
    const result = compareSnapshots(pair.expected, pair.actual);
    if (result.equal) {
      console.log(`shadow compare OK: ${scenarioName}`);
      return 0;
    }
    console.log(JSON.stringify(result.diffs, null, 2));
    return 1;
  }

  const actual = await runTsScenario(manifestPath);
  if (args.update) {
    fs.writeFileSync(expectedPath, `${JSON.stringify(actual, null, 2)}\n`, "utf8");
    console.log(`shadow compare updated: ${scenarioName} -> ${expectedPath}`);
    return 0;
  }
  if (!fs.existsSync(expectedPath)) {
    throw new Error(`缺少 expected.json: ${expectedPath}（可加 --update 生成基线）`);
  }
  const expected = readJsonObject(expectedPath, "expected");
  const pair = restrictOutputs(expected, actual as unknown as Record<string, unknown>, args.onlyOutputs);
  const result = compareSnapshots(pair.expected, pair.actual);
  if (result.equal) {
    console.log(`shadow compare OK: ${scenarioName}`);
    return 0;
  }
  console.log(JSON.stringify(result.diffs, null, 2));
  return 1;
}

if (isDirectCliInvocation("shadow-compare.ts")) {
  void runCli(process.argv.slice(2))
    .then((code) => {
      process.exitCode = code;
    })
    .catch((err: unknown) => {
      console.error(err instanceof Error ? err.message : String(err));
      process.exitCode = 2;
    });
}
