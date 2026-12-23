import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { MASKED_CONFIG_VALUE } from "../src/lib/config-mask.js";
import { DEFAULT_CHANGE_POLL_SEC, VEHICLE_POLL_DEFAULTS } from "../src/lib/poll-schedule.js";
import { parseTrayDisplay } from "../src/lib/tray-display.js";
import {
  CHANGE_ENV_KEYS,
  GENERAL_ENV_KEYS,
  MAP_ENV_KEYS,
  TRAY_ENV_KEYS,
  VEHICLE_ENV_KEYS,
} from "./env-file.js";
import { FOTA_POLL_SEC, parsePollSec } from "./poll-interval.js";
import { DEFAULT_VEHICLE_ALERT_CONFIG } from "./vehicle-alerts.js";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SCHEMA_PATH = path.join(ROOT, "docs", "contracts", "env.schema.json");
const SCHEMA_DOC_PATH = path.join(ROOT, "docs", "contracts", "env.md");
const EXAMPLE_ENV_PATH = path.join(ROOT, "deploy", ".env.example");

const SCAN_DIRS = ["scripts", "electron", "src", "apps", "deploy"];
const CODE_EXTENSIONS = new Set([".ts", ".tsx", ".js", ".mjs", ".cjs"]);
const SKIP_DIRS = new Set(["node_modules", "dist", ".git", "release", "build"]);
const EXPECTED_GROUPS = ["vehicle", "change", "general", "map", "runtime", "side-features"];

interface SchemaVariable {
  name: string;
  group: string;
  sensitive: boolean;
  default: string | null;
  type: string;
  aliases?: string[];
  dynamic?: boolean;
  boolean?: boolean;
  booleanInverted?: boolean;
  configSections: string[];
  maskedByConfigApi: boolean;
  min?: number;
  max?: number | null;
  source: string[];
  notes?: string;
}

interface SchemaAlias {
  name: string;
  target: string;
  resolution: string;
  source: string[];
  notes?: string;
}

interface DynamicSuffix {
  suffix: string;
  variable: string;
  fallbackAlias?: string;
  default: string | null;
}

interface DynamicPrefix {
  id: string;
  prefix: string;
  fallbackPrefix?: string;
  helper: string;
  source: string[];
  resolution: string;
  fallbackSemantics: string;
  knownSuffixes: DynamicSuffix[];
}

interface EnvSchema {
  version: number;
  generatedFrom: { commit: string; shortCommit: string; branch: string; files: string[] };
  groups: { id: string; label: string; description: string }[];
  variables: SchemaVariable[];
  aliases: SchemaAlias[];
  dynamicPrefixes: DynamicPrefix[];
  mask: {
    placeholder: string;
    placeholderLength: number;
    maskedSuffixPattern: string;
    emptyValuesStayEmpty: boolean;
    sources: string[];
  };
  configApi: {
    maxBodyBytes: number;
    get: { path: string; responseSections: string[] };
    put: { path: string; keyArray: string; targetSection: string; returnedInGet: boolean; notes?: string }[];
  };
  polling: {
    minSec: number;
    vehicle: {
      driving: { variable: string; defaultSec: number };
      day: { variable: string; defaultSec: number };
      night: { variable: string; defaultSec: number };
      fota: { intervalSec: number };
    };
    change: { variable: string; fallbackVariable: string; defaultSec: number };
    stockWatch: { variable: string; defaultSec: number; minSec: number };
  };
  alerts: {
    lowSoc: { variable: string; defaultPercent: number; min: number };
    cooldown: { variable: string; defaultMinutes: number; minExclusiveMinutes: number };
    tyre: { minBar: number; maxBar: number; maxTempC: number };
  };
  trayDisplay: { variable: string; validValues: string[]; defaultValues: string[]; separator: string };
  appMode: { variable: string; values: string[] };
}

/**
 * 扫描允许跳过的键。约定：只允许两类键进入此表，且必须逐项写明原因：
 * 1. 测试专用：只在测试/回放工具中注入或读取、不属于应用配置契约的键；
 * 2. 运行/部署期由宿主注入、不属于配置契约的键。当前运行期变量（NIO_APP_MODE / NIO_DATA_DIR /
 *    NIO_ENV_FILE / NIO_PROJECT_ROOT / NIO_USER_DATA / NIO_FETCH_* / NIO_DASH_* / NIO_WEB_PASSWORD 等）
 *    已全部纳入 schema 的 runtime 组，因此无需跳过。
 * 禁止用通配符或按前缀放宽；新增键若未在 schema 中覆盖且不在本表，测试必须失败。
 */
const ENV_SCAN_ALLOWLIST: Record<string, string> = {
  // 影子回放测试预加载器（scripts/shadow-preload.ts，非应用配置）：
  NIO_SHADOW_NOW: "测试专用：影子回放预加载器用来固定 Date.now() 的毫秒时间戳输入，不在生产配置中读取",
  NIO_SHADOW_PRELOAD: "测试专用：影子回放预加载器写入的生效标记（值为 1），用于校验 --import 已加载，不是应用配置",
};

const PROCESS_ENV_DOT = String.raw`\bprocess\.env\??\.(NIO_[A-Z0-9_]+)\b`;
const PROCESS_ENV_BRACKET = String.raw`\bprocess\.env\??\[\s*["'\x60](NIO_[A-Z0-9_]+)["'\x60]\s*\]`;
const DYNAMIC_TEMPLATE_PREFIX = String.raw`\bprocess\.env\??\[\s*\x60([A-Z][A-Z0-9_]*)\$\{`;
const VEHICLE_ENV_HELPER_CALL = String.raw`\breadVehicleEnv\(\s*["']([A-Z0-9_]+)["']`;
const CHANGE_ENV_HELPER_CALL = String.raw`\breadChangeEnv\(\s*["']([A-Z0-9_]+)["']`;
const ENV_HELPER_DEFINITION = String.raw`\bfunction\s+(read[A-Za-z0-9_]*Env)\s*\(`;

function loadSchema(): EnvSchema {
  assert.equal(fs.existsSync(SCHEMA_PATH), true, "缺少 docs/contracts/env.schema.json");
  return JSON.parse(fs.readFileSync(SCHEMA_PATH, "utf8")) as EnvSchema;
}

function collectSourceFiles(dir: string, out: string[] = []): string[] {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name.startsWith(".") && entry.name !== ".env.example") continue;
    if (entry.isDirectory()) {
      if (SKIP_DIRS.has(entry.name)) continue;
      collectSourceFiles(path.join(dir, entry.name), out);
      continue;
    }
    if (!entry.isFile()) continue;
    if (entry.name.endsWith(".test.ts") || entry.name.endsWith(".test.tsx")) continue;
    if (entry.name.endsWith(".test.js") || entry.name.endsWith(".test.mjs")) continue;
    if (!CODE_EXTENSIONS.has(path.extname(entry.name))) continue;
    out.push(path.join(dir, entry.name));
  }
  return out;
}

interface EnvRead {
  key: string;
  file: string;
  line: number;
}

function scanLiteralEnvReads(files: string[]): EnvRead[] {
  const reads: EnvRead[] = [];
  for (const file of files) {
    const rel = path.relative(ROOT, file);
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    lines.forEach((text, index) => {
      for (const match of text.matchAll(new RegExp(PROCESS_ENV_DOT, "g"))) {
        reads.push({ key: match[1], file: rel, line: index + 1 });
      }
      for (const match of text.matchAll(new RegExp(PROCESS_ENV_BRACKET, "g"))) {
        reads.push({ key: match[1], file: rel, line: index + 1 });
      }
    });
  }
  return reads;
}

function matchesAny(text: string, regexSource: string): RegExpExecArray[] {
  return [...text.matchAll(new RegExp(regexSource, "g"))];
}

const sourceFiles = SCAN_DIRS.flatMap((dir) => collectSourceFiles(path.join(ROOT, dir)));

test("env schema has the required frozen structure", () => {
  const schema = loadSchema();
  assert.equal(schema.version, 1);
  assert.match(schema.generatedFrom.commit, /^[0-9a-f]{7,40}$/);
  assert.ok(schema.generatedFrom.shortCommit.length >= 7);
  assert.ok(schema.generatedFrom.files.length > 0, "generatedFrom.files 不能为空");
  for (const file of schema.generatedFrom.files) {
    assert.equal(fs.existsSync(path.join(ROOT, file)), true, `generatedFrom.files 引用了不存在的文件: ${file}`);
  }

  const groupIds = schema.groups.map((group) => group.id);
  assert.deepEqual([...groupIds].sort(), [...EXPECTED_GROUPS].sort());
  assert.equal(new Set(groupIds).size, groupIds.length, "groups.id 必须唯一");
  for (const group of schema.groups) {
    assert.ok(group.label.trim().length > 0);
    assert.ok(group.description.trim().length > 0);
  }

  assert.ok(schema.variables.length > 0, "variables 不能为空");
  const names = new Set<string>();
  for (const variable of schema.variables) {
    assert.match(variable.name, /^[A-Z][A-Z0-9_]*$/, `非法变量名: ${variable.name}`);
    assert.equal(names.has(variable.name), false, `变量重复: ${variable.name}`);
    names.add(variable.name);
    assert.ok(groupIds.includes(variable.group), `${variable.name} 的分组不存在: ${variable.group}`);
    assert.equal(typeof variable.sensitive, "boolean", `${variable.name}.sensitive 必须是布尔值`);
    assert.ok(
      variable.default === null || typeof variable.default === "string",
      `${variable.name}.default 必须是字符串或 null`,
    );
    assert.equal(typeof variable.type, "string");
    assert.ok(Array.isArray(variable.configSections));
    for (const section of variable.configSections) {
      assert.ok(
        ["vehicle", "change", "general", "map", "tray"].includes(section),
        `${variable.name} 引用了未知配置段: ${section}`,
      );
    }
    assert.equal(typeof variable.maskedByConfigApi, "boolean");
    if (variable.min !== undefined) assert.equal(typeof variable.min, "number");
    if (variable.max !== undefined && variable.max !== null) {
      assert.equal(typeof variable.max, "number");
      if (variable.min !== undefined) assert.ok(variable.min <= variable.max, `${variable.name} min 大于 max`);
    }
    assert.ok(Array.isArray(variable.source) && variable.source.length > 0, `${variable.name} 缺少 source`);
    for (const source of variable.source) {
      assert.equal(fs.existsSync(path.join(ROOT, source)), true, `${variable.name} 的 source 不存在: ${source}`);
    }
  }

  const aliasNames = new Set<string>();
  for (const alias of schema.aliases) {
    assert.match(alias.name, /^NIO_[A-Z0-9_]+$/);
    assert.equal(aliasNames.has(alias.name), false, `别名重复: ${alias.name}`);
    assert.equal(names.has(alias.name), false, `别名不应同时是主变量: ${alias.name}`);
    aliasNames.add(alias.name);
    assert.ok(names.has(alias.target), `别名 ${alias.name} 指向未知变量 ${alias.target}`);
    assert.ok(alias.resolution.trim().length > 0);
    assert.ok(alias.source.length > 0);
    for (const source of alias.source) {
      assert.equal(fs.existsSync(path.join(ROOT, source)), true, `别名 ${alias.name} 的 source 不存在: ${source}`);
    }
  }
  assert.equal(schema.aliases.length, 21, "兼容别名数量应为 21");

  assert.ok(schema.dynamicPrefixes.length >= 2);
  for (const dynamic of schema.dynamicPrefixes) {
    assert.ok(dynamic.prefix.endsWith("_"), `动态前缀必须以 _ 结尾: ${dynamic.prefix}`);
    assert.ok(dynamic.helper.length > 0);
    assert.ok(dynamic.source.length > 0);
    for (const known of dynamic.knownSuffixes) {
      assert.equal(names.has(known.variable), true, `动态变量未在 variables 中登记: ${known.variable}`);
      assert.equal(known.variable, `${dynamic.prefix}${known.suffix}`);
    }
  }
  assert.deepEqual(
    schema.dynamicPrefixes.map((item) => item.prefix).sort(),
    ["NIO_CHANGE_", "NIO_VEHICLE_"],
  );
});

test("schema mask and polling constants stay aligned with source", () => {
  const schema = loadSchema();
  assert.equal(schema.mask.placeholder, MASKED_CONFIG_VALUE);
  assert.equal(schema.mask.placeholderLength, MASKED_CONFIG_VALUE.length);
  assert.equal([...MASKED_CONFIG_VALUE].every((char) => char === "\u2022"), true);
  assert.equal(schema.mask.emptyValuesStayEmpty, true);

  const maskRegex = new RegExp(schema.mask.maskedSuffixPattern);
  for (const variable of schema.variables) {
    const expectedMasked = variable.configSections.length > 0 && maskRegex.test(variable.name);
    assert.equal(
      variable.maskedByConfigApi,
      expectedMasked,
      `${variable.name}.maskedByConfigApi 应由遮罩规则与配置段成员关系推导`,
    );
    if (variable.maskedByConfigApi) {
      assert.equal(variable.sensitive, true, `${variable.name} 被遮罩时必须标记 sensitive`);
    }
    if (variable.boolean) {
      assert.ok(variable.default === "0" || variable.default === "1", `${variable.name} 布尔变量默认值应为 0/1`);
    }
  }
  const gpu = schema.variables.find((item) => item.name === "NIO_DISABLE_GPU");
  assert.ok(gpu);
  assert.equal(gpu.boolean, true);
  assert.equal(gpu.booleanInverted, true);

  assert.equal(schema.polling.minSec, parsePollSec("1", 900));
  assert.equal(schema.polling.minSec, 15);
  assert.equal(schema.polling.vehicle.driving.defaultSec, VEHICLE_POLL_DEFAULTS.driving);
  assert.equal(schema.polling.vehicle.day.defaultSec, VEHICLE_POLL_DEFAULTS.day);
  assert.equal(schema.polling.vehicle.night.defaultSec, VEHICLE_POLL_DEFAULTS.night);
  assert.equal(schema.polling.vehicle.fota.intervalSec, FOTA_POLL_SEC);
  assert.equal(schema.polling.change.defaultSec, DEFAULT_CHANGE_POLL_SEC);

  assert.equal(schema.alerts.lowSoc.defaultPercent, DEFAULT_VEHICLE_ALERT_CONFIG.lowSoc);
  assert.equal(schema.alerts.cooldown.defaultMinutes, DEFAULT_VEHICLE_ALERT_CONFIG.cooldownMs / 60_000);
  assert.equal(schema.alerts.tyre.minBar, DEFAULT_VEHICLE_ALERT_CONFIG.tyreMinBar);
  assert.equal(schema.alerts.tyre.maxBar, DEFAULT_VEHICLE_ALERT_CONFIG.tyreMaxBar);
  assert.equal(schema.alerts.tyre.maxTempC, DEFAULT_VEHICLE_ALERT_CONFIG.tyreMaxTemp);

  assert.deepEqual(schema.trayDisplay.defaultValues, parseTrayDisplay(undefined));
  assert.deepEqual(schema.trayDisplay.defaultValues, parseTrayDisplay("not-a-field"));
  assert.equal(schema.trayDisplay.separator, ",");
  assert.equal(schema.configApi.maxBodyBytes, 256 * 1024);
  assert.deepEqual(schema.configApi.get.responseSections, ["vehicle", "change", "general", "map"]);
  assert.equal(schema.appMode.variable, "NIO_APP_MODE");
  assert.deepEqual(schema.appMode.values, ["electron", "docker", "unset"]);
});

test("every literal process.env.NIO_* read is covered by env.schema.json", () => {
  const schema = loadSchema();
  const variableNames = new Set(schema.variables.map((variable) => variable.name));
  const aliasNames = new Set(schema.aliases.map((alias) => alias.name));
  const primaryPrefixes = schema.dynamicPrefixes.map((item) => item.prefix);

  const covered = (key: string): boolean =>
    variableNames.has(key) ||
    aliasNames.has(key) ||
    primaryPrefixes.some((prefix) => key.startsWith(prefix));

  const reads = scanLiteralEnvReads(sourceFiles);
  assert.ok(reads.length > 100, `预期扫描到大量 NIO_* 读取，实际只有 ${reads.length} 处`);

  const byKey = new Map<string, EnvRead[]>();
  for (const read of reads) {
    const list = byKey.get(read.key) ?? [];
    list.push(read);
    byKey.set(read.key, list);
  }

  const missing = [...byKey.keys()].filter((key) => !covered(key) && !(key in ENV_SCAN_ALLOWLIST));
  const details = missing
    .sort()
    .map((key) => {
      const sample = (byKey.get(key) ?? []).slice(0, 3).map((read) => `${read.file}:${read.line}`).join(", ");
      return `- ${key} (${sample})`;
    })
    .join("\n");
  assert.deepEqual(missing, [], `以下 NIO_* 变量未被 env.schema.json 覆盖，请登记到 variables/aliases/动态前缀：\n${details}`);

  // 非动态回退别名必须在源码中至少有一个 process.env.NIO_* 读取点，避免凭空造字段。
  const allReadKeys = new Set(byKey.keys());
  for (const alias of schema.aliases) {
    const dynamicAlias = schema.dynamicPrefixes.some((item) =>
      item.fallbackPrefix &&
      alias.name.startsWith(item.fallbackPrefix) &&
      item.knownSuffixes.some((known) => known.fallbackAlias === alias.name),
    );
    if (!dynamicAlias) {
      assert.equal(allReadKeys.has(alias.name), true, `别名 ${alias.name} 在源码中没有读取点`);
    }
  }
});

test("dynamic environment prefixes and helper suffixes match the code", () => {
  const schema = loadSchema();
  const variableNames = new Set(schema.variables.map((variable) => variable.name));
  const aliasByName = new Map(schema.aliases.map((alias) => [alias.name, alias]));

  const discoveredPrefixes = new Set<string>();
  const helperDefinitions = new Set<string>();
  const vehicleSuffixes = new Set<string>();
  const changeSuffixes = new Set<string>();

  for (const file of sourceFiles) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of matchesAny(text, DYNAMIC_TEMPLATE_PREFIX)) discoveredPrefixes.add(match[1]);
    for (const match of matchesAny(text, ENV_HELPER_DEFINITION)) helperDefinitions.add(match[1]);
    for (const match of matchesAny(text, VEHICLE_ENV_HELPER_CALL)) vehicleSuffixes.add(match[1]);
    for (const match of matchesAny(text, CHANGE_ENV_HELPER_CALL)) changeSuffixes.add(match[1]);
  }

  const declaredPrefixes = new Set(
    schema.dynamicPrefixes.flatMap((item) => [item.prefix, ...(item.fallbackPrefix ? [item.fallbackPrefix] : [])]),
  );
  assert.ok(discoveredPrefixes.size > 0, "未扫描到动态 process.env 模板读取");
  for (const prefix of discoveredPrefixes) {
    assert.equal(declaredPrefixes.has(prefix), true, `动态前缀 ${prefix} 未在 env.schema.json 声明`);
  }

  const declaredHelpers = new Set(schema.dynamicPrefixes.map((item) => item.helper));
  assert.deepEqual([...helperDefinitions].sort(), [...declaredHelpers].sort(), "存在未登记的环境读取辅助函数");

  const vehicle = schema.dynamicPrefixes.find((item) => item.id === "vehicle");
  const change = schema.dynamicPrefixes.find((item) => item.id === "change");
  assert.ok(vehicle && change);
  assert.ok(vehicle.fallbackPrefix === "NIO_");

  assert.ok(vehicleSuffixes.size > 0, "未扫描到 readVehicleEnv 调用");
  for (const suffix of vehicleSuffixes) {
    const variableName = `NIO_VEHICLE_${suffix}`;
    assert.equal(variableNames.has(variableName), true, `readVehicleEnv(${suffix}) 未在 variables 中登记为 ${variableName}`);
    assert.ok(
      vehicle.knownSuffixes.some((known) => known.suffix === suffix && known.variable === variableName),
      `readVehicleEnv(${suffix}) 未在 dynamicPrefixes.knownSuffixes 中登记`,
    );
    const alias = aliasByName.get(suffix === "ID" ? "NIO_ID" : `NIO_${suffix}`);
    assert.ok(alias, `readVehicleEnv(${suffix}) 缺少兼容别名 NIO_${suffix}`);
    assert.equal(alias.target, variableName);
    assert.ok(vehicle.knownSuffixes.some((known) => known.suffix === suffix && known.fallbackAlias === alias.name));
  }

  assert.ok(changeSuffixes.size > 0, "未扫描到 readChangeEnv 调用");
  for (const suffix of changeSuffixes) {
    const variableName = `NIO_CHANGE_${suffix}`;
    assert.equal(variableNames.has(variableName), true, `readChangeEnv(${suffix}) 未在 variables 中登记为 ${variableName}`);
    assert.ok(
      change.knownSuffixes.some((known) => known.suffix === suffix && known.variable === variableName),
      `readChangeEnv(${suffix}) 未在 dynamicPrefixes.knownSuffixes 中登记`,
    );
  }
});

test("env-file.ts key arrays and /api/config sections are fully covered", () => {
  const schema = loadSchema();
  const variablesByName = new Map(schema.variables.map((variable) => [variable.name, variable]));
  const arraysBySection: Record<string, readonly string[]> = {
    vehicle: VEHICLE_ENV_KEYS,
    change: CHANGE_ENV_KEYS,
    general: GENERAL_ENV_KEYS,
    tray: TRAY_ENV_KEYS,
    map: MAP_ENV_KEYS,
  };

  for (const [section, keys] of Object.entries(arraysBySection)) {
    const schemaKeys = schema.variables
      .filter((variable) => variable.configSections.includes(section))
      .map((variable) => variable.name)
      .sort();
    assert.deepEqual(schemaKeys, [...keys].sort(), `${section} 配置段键集合与 schema 不一致`);
    for (const key of keys) {
      const variable = variablesByName.get(key);
      assert.ok(variable, `${section} 配置段键 ${key} 未在 variables 中登记`);
      assert.ok(variable.configSections.includes(section), `${key} 缺少 configSections.${section}`);
    }
  }

  for (const key of VEHICLE_ENV_KEYS) assert.equal(variablesByName.get(key)?.group, "vehicle");
  for (const key of CHANGE_ENV_KEYS) assert.equal(variablesByName.get(key)?.group, "change");
  for (const key of GENERAL_ENV_KEYS) assert.equal(variablesByName.get(key)?.group, "general");
  for (const key of MAP_ENV_KEYS) assert.equal(variablesByName.get(key)?.group, "map");
  assert.equal(variablesByName.get("NIO_TRAY_DISPLAY")?.group, "general");

  const putPaths = schema.configApi.put.map((item) => `${item.path}:${item.keyArray}`).sort();
  assert.deepEqual(putPaths, [
    "/api/config/change:CHANGE_ENV_KEYS",
    "/api/config/map:MAP_ENV_KEYS",
    "/api/config/tray:TRAY_ENV_KEYS",
    "/api/config/vehicle:VEHICLE_ENV_KEYS",
  ]);
  const returnedSections = schema.configApi.put.filter((item) => item.returnedInGet).map((item) => item.targetSection).sort();
  assert.deepEqual(returnedSections, ["change", "general", "map", "vehicle"]);
  assert.equal(schema.configApi.put.find((item) => item.path === "/api/config/tray")?.targetSection, "general");
});

test("deploy/.env.example keys and env-config form fields are covered", () => {
  const schema = loadSchema();
  const variableNames = new Set(schema.variables.map((variable) => variable.name));
  const aliasNames = new Set(schema.aliases.map((alias) => alias.name));
  const primaryPrefixes = schema.dynamicPrefixes.map((item) => item.prefix);
  const covered = (key: string): boolean =>
    variableNames.has(key) || aliasNames.has(key) || primaryPrefixes.some((prefix) => key.startsWith(prefix));

  assert.equal(fs.existsSync(EXAMPLE_ENV_PATH), true);
  const exampleKeys = new Set<string>();
  for (const line of fs.readFileSync(EXAMPLE_ENV_PATH, "utf8").split(/\r?\n/)) {
    // 同一文件里注释行也是文档化的配置示例（如 NIO_ALERT_LOW_SOC / NIO_ALERT_COOLDOWN_MIN），必须一并覆盖。
    const match = /^\s*#?\s*([A-Z][A-Z0-9_]*)=/.exec(line);
    if (match) exampleKeys.add(match[1]);
  }
  assert.ok(exampleKeys.size > 0, "未从 deploy/.env.example 解析出任何键");
  const missingExample = [...exampleKeys].filter((key) => !covered(key));
  assert.deepEqual(missingExample, [], `deploy/.env.example 中以下键未被 env.schema.json 覆盖: ${missingExample.join(", ")}`);
  assert.ok(exampleKeys.has("NIO_WEB_PASSWORD"));
  assert.ok(exampleKeys.has("NIO_ALERT_LOW_SOC"));
  assert.ok(exampleKeys.has("NIO_STOCK_WATCH_POLL_SEC"));

  const envConfigPath = path.join(ROOT, "src", "lib", "env-config.ts");
  const envConfigText = fs.readFileSync(envConfigPath, "utf8");
  const fieldKeys = [...envConfigText.matchAll(/key:\s*"(NIO_[A-Z0-9_]+)"/g)].map((match) => match[1]);
  assert.ok(fieldKeys.length > 0, "未从 src/lib/env-config.ts 解析出表单字段");
  const missingFields = [...new Set(fieldKeys)].filter((key) => !covered(key));
  assert.deepEqual(missingFields, [], `env-config.ts 表单字段未被 schema 覆盖: ${missingFields.join(", ")}`);
});

test("scan allowlist is explicit, documented and unused for covered keys", () => {
  const schema = loadSchema();
  const variableNames = new Set(schema.variables.map((variable) => variable.name));
  const aliasNames = new Set(schema.aliases.map((alias) => alias.name));
  const primaryPrefixes = schema.dynamicPrefixes.map((item) => item.prefix);
  const covered = (key: string): boolean =>
    variableNames.has(key) || aliasNames.has(key) || primaryPrefixes.some((prefix) => key.startsWith(prefix));

  for (const [key, reason] of Object.entries(ENV_SCAN_ALLOWLIST)) {
    assert.match(key, /^NIO_[A-Z0-9_]+$/);
    assert.ok(reason.trim().length >= 10, `allowlist 键 ${key} 必须写明原因`);
    assert.equal(covered(key), false, `allowlist 键 ${key} 已被 schema 覆盖，应删除 allowlist 项`);
  }
});

test("contract doc exists, references the schema and lists every variable/alias", () => {
  assert.equal(fs.existsSync(SCHEMA_DOC_PATH), true, "缺少 docs/contracts/env.md");
  const doc = fs.readFileSync(SCHEMA_DOC_PATH, "utf8");
  assert.ok(doc.includes("env.schema.json"));
  assert.ok(doc.includes("64537d9"));
  assert.ok(doc.includes("NIO_VEHICLE_POLL_DRIVING_SEC"));
  assert.ok(doc.includes("••••••••"));
  assert.ok(doc.includes("NIO_APP_MODE"));
  const schema = loadSchema();
  for (const variable of schema.variables) {
    assert.ok(doc.includes(variable.name), `docs/contracts/env.md 未列出变量 ${variable.name}`);
  }
  for (const alias of schema.aliases) {
    assert.ok(doc.includes(alias.name), `docs/contracts/env.md 未列出别名 ${alias.name}`);
  }
});
