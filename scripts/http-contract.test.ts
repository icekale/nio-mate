import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const DOC_REL = "docs/contracts/http-api.md";
const OPENAPI_REL = "docs/contracts/http-api.openapi.json";
const read = (rel: string): string => fs.readFileSync(path.join(ROOT, rel), "utf8");
const exists = (rel: string): boolean => fs.existsSync(path.join(ROOT, rel));

type HttpMethod = "get" | "post" | "put" | "delete";
interface RouteSpec {
  path: string;
  methods: HttpMethod[];
  /** 默认进入 OpenAPI；静态 / 原始文件 / 兜底路由与模板已覆盖的字面量不重复进 OpenAPI。 */
  openapi?: boolean;
}

/**
 * 冻结的 app-server 路由清单（基准入口 A，亦被 Docker apps/session 的 Workspace 代理）。
 *
 * 清单与 scripts/app-server.ts、scripts/stock-watch-api.ts、scripts/vehicle-photos.ts、
 * scripts/card-layout-api.ts、scripts/env-config-api.ts 的源码字面量 / 路径正则一致：
 * - 前 49 项（直到 /data/stock-watch.json）是实际路由；
 * - `openapi: false` 的项包括：
 *   - `/`：SPA index.html 兜底（不是 JSON API）；
 *   - `/api/{path}`：未匹配 `/api/*` 的统一 404 / 405 兜底，不是独立资源；
 *   - `/data/{name}` 与 `/data/stock-watch.json`：原始文件响应（JSON / 图片等，MIME 取决于扩展名），
 *     不进 OpenAPI 的 JSON 操作清单，已在 docs/contracts/http-api.md 逐条列出；
 *   - `/config/vehicle|change|tray|map`：env-config-api.ts 中的字面量分支，语义上由
 *     `/config/{section}`（以及别名 `/api/config/{section}`）模板统一描述，OpenAPI 只保留模板。
 * - 别名与规范路径并列冻结：`/fetch-log`、`/trigger*` 与 `/api/fetch-*`、`/config*` 与 `/api/config*`。
 */
const APP_ROUTES: RouteSpec[] = [
  { path: "/health", methods: ["get"] },
  { path: "/__internal/fetch-log", methods: ["post"], openapi: false },
  { path: "/__internal/mystery-box-blackbox", methods: ["post"], openapi: false },
  { path: "/api/fetch-log", methods: ["get"] },
  { path: "/fetch-log", methods: ["get"] },
  { path: "/api/storage-files", methods: ["get"] },
  { path: "/api/checkin-history", methods: ["get"] },
  { path: "/api/tray", methods: ["get"] },
  { path: "/api/analytics", methods: ["get"] },
  { path: "/api/drives", methods: ["get"] },
  { path: "/api/drives/{id}", methods: ["get"] },
  { path: "/api/vehicle-states", methods: ["get"] },
  { path: "/api/software-updates", methods: ["get"] },
  { path: "/api/energy-summary", methods: ["get"] },
  { path: "/api/energy-sessions", methods: ["get"] },
  { path: "/api/energy-sessions/{id}", methods: ["get"] },
  { path: "/api/energy-sessions/{id}/cost", methods: ["put", "post"] },
  { path: "/api/geofences", methods: ["get", "post"] },
  { path: "/api/geofences/{id}", methods: ["put", "post", "delete"] },
  { path: "/api/car-settings", methods: ["get", "put", "post"] },
  { path: "/api/global-settings", methods: ["get", "put", "post"] },
  { path: "/api/welfare", methods: ["get"] },
  { path: "/api/welfare/refresh", methods: ["post"] },
  { path: "/api/backup", methods: ["get", "post"] },
  { path: "/api/stock-watch", methods: ["get"] },
  { path: "/api/stock-watch/check", methods: ["post"] },
  { path: "/api/stock-watch/auth", methods: ["put"] },
  { path: "/api/stock-watch/poll-sec", methods: ["put"] },
  { path: "/api/stock-watch/ack-alert", methods: ["post"] },
  { path: "/api/vehicle-photos", methods: ["get"] },
  { path: "/api/vehicle-photos/{angle}", methods: ["get", "put", "delete"] },
  { path: "/api/auth-slots", methods: ["get"] },
  { path: "/api/quick-auth", methods: ["post"] },
  { path: "/api/geocode/reverse", methods: ["get"] },
  { path: "/api/card-layout", methods: ["get", "put"] },
  { path: "/api/config", methods: ["get"] },
  { path: "/api/config/{section}", methods: ["put"] },
  { path: "/config", methods: ["get"] },
  { path: "/config/{section}", methods: ["put"] },
  { path: "/config/vehicle", methods: ["put"], openapi: false },
  { path: "/config/change", methods: ["put"], openapi: false },
  { path: "/config/tray", methods: ["put"], openapi: false },
  { path: "/config/map", methods: ["put"], openapi: false },
  { path: "/trigger", methods: ["post"] },
  { path: "/api/fetch-now", methods: ["post"] },
  { path: "/trigger/vehicle", methods: ["post"] },
  { path: "/api/fetch-vehicle", methods: ["post"] },
  { path: "/trigger/change", methods: ["post"] },
  { path: "/api/fetch-change", methods: ["post"] },
  { path: "/trigger/checkin", methods: ["post"] },
  { path: "/api/fetch-checkin", methods: ["post"] },
  { path: "/", methods: ["get"], openapi: false },
  { path: "/api/{path}", methods: ["get", "post", "put", "delete"], openapi: false },
  { path: "/data/{name}", methods: ["get"], openapi: false },
  { path: "/data/stock-watch.json", methods: ["get"], openapi: false },
];

/**
 * Docker 入口（apps/session/server.ts）的路径清单。
 * `/api/{path}` 与 `/data/{path}` 是代理分支；`/api/vehicle-photos/{angle}` 是代理分支里的
 * GET 绑定车辆照片例外；其余为 session 自有路由、登录页 / WebSocket 与 `web/` 静态入口。
 */
const SESSION_ROUTE_PATHS = [
  "/",
  "/health",
  "/auth/login",
  "/api/session",
  "/api/login",
  "/api/renew",
  "/api/verify",
  "/api/select",
  "/api/cancel",
  "/api/logout",
  "/screen",
  "/modules/index.html",
  "/api/{path}",
  "/data/{path}",
  "/api/vehicle-photos/{angle}",
];

const HTTP_METHODS = new Set(["get", "post", "put", "delete", "patch", "head", "options", "trace"]);

function normalizePath(route: string): string {
  return route.replace(/\{[^}]+\}/g, ":p").replace(/:[A-Za-z][A-Za-z0-9_]*/g, ":p");
}

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * 把源码中的路由提取分成三类：
 * 1. `pathname === "..."` / `url === "..."` 等字面量比较；
 * 2. `pathname.startsWith("...")` 前缀（转成 `...:p`）；
 * 3. 以 `.exec(pathname)` 匹配的路径正则（例如 `/^\/api\/energy-sessions\/([^/]+)\/cost$/`）。
 * 所有提取结果都归一到 `:p` 参数占位，避免 `:id` / `:angle` 命名差异造成假漂移。
 */
const ROUTE_VARS = ["pathname", "apiPath", "url", "req\\.url"];

function extractComparisons(source: string, operator: "===" | "!=="): string[] {
  const re = new RegExp(
    `(?<![\\w.])(?:${ROUTE_VARS.join("|")})\\s*${operator}\\s*(["'])([^"']+)\\1`,
    "g",
  );
  return [...source.matchAll(re)].map((match) => match[2]);
}

function extractPrefixes(source: string): string[] {
  const re = new RegExp(
    `(?<![\\w.])(?:${ROUTE_VARS.join("|")})\\.startsWith\\(\\s*(["'])([^"']+)\\1\\s*\\)`,
    "g",
  );
  return [...source.matchAll(re)].map((match) => `${match[2]}{param}`);
}

function extractRegexRoutes(source: string): string[] {
  const routes: string[] = [];
  for (const line of source.split("\n")) {
    if (!line.includes(".exec(pathname)")) continue;
    const match = /\/\^(.+?)\$\/\.exec\(pathname\)/.exec(line);
    if (!match) continue;
    const body = match[1]
      .replace(/\\\//g, "/")
      // 路径正则里的参数捕获组统一视为一个路径段
      .replace(/\([^)]*\)(?:\+|\*)?/g, ":param");
    routes.push(body);
  }
  return routes;
}

function extractNamedSet(source: string, name: string): string[] {
  const block = new RegExp(`const ${name} = new Set\\(\\[([\\s\\S]*?)\\]\\)`).exec(source);
  assert.ok(block, `source must declare ${name}`);
  return [...block[1].matchAll(/['"]([^'"]+)['"]/g)].map((match) => match[1]);
}

function extractAppServerRoutes(): Set<string> {
  // app-server 把侧功能路由交给独立 handler 模块，因此把这些模块一并扫描；
  // 否则 stock-watch* / vehicle-photos* / config* 的字面量会漏检。
  const files = [
    "scripts/app-server.ts",
    "scripts/stock-watch-api.ts",
    "scripts/vehicle-photos.ts",
    "scripts/card-layout-api.ts",
    "scripts/env-config-api.ts",
  ];
  const routes = new Set<string>();
  for (const file of files) {
    const source = read(file);
    for (const route of extractComparisons(source, "===")) routes.add(normalizePath(route));
    for (const route of extractPrefixes(source)) routes.add(normalizePath(route));
    for (const route of extractRegexRoutes(source)) routes.add(normalizePath(route));
  }
  return routes;
}

function extractSessionRoutes(): Set<string> {
  const source = read("apps/session/server.ts");
  const routes = new Set<string>();
  for (const route of extractComparisons(source, "===")) routes.add(normalizePath(route));
  for (const route of extractComparisons(source, "!==")) routes.add(normalizePath(route));
  for (const route of extractPrefixes(source)) routes.add(normalizePath(route));
  for (const route of extractNamedSet(source, "sessionRoutes")) routes.add(normalizePath(route));
  return routes;
}

function routeMatchesDoc(pathSpec: string): RegExp {
  const pattern = pathSpec
    .split("/")
    .map((segment) =>
      segment.startsWith("{") || segment.startsWith(":")
        ? "(?::[A-Za-z][A-Za-z0-9]*|\\{[^}/]+\\})"
        : escapeRegExp(segment),
    )
    .join("/");
  return new RegExp(pattern);
}

function evalByteExpression(expression: string): number {
  const factors = expression
    .split("*")
    .map((part) => part.trim().replace(/_/g, ""));
  assert.ok(factors.length > 0, `empty byte expression: ${expression}`);
  let value = 1;
  for (const factor of factors) {
    assert.match(factor, /^\d+$/, `unsupported byte expression: ${expression}`);
    value *= Number(factor);
  }
  return value;
}

function formatNumber(value: number): string {
  return String(value).replace(/\B(?=(\d{3})+(?!\d))/g, ",");
}

test("OpenAPI document parses with the frozen info, paths and component schemas", () => {
  assert.ok(exists(OPENAPI_REL), `${OPENAPI_REL} must exist`);
  const document = JSON.parse(read(OPENAPI_REL)) as {
    openapi?: string;
    info?: { title?: string; version?: string; description?: string };
    servers?: Array<{ url?: string }>;
    paths?: Record<string, Record<string, unknown>>;
    components?: { schemas?: Record<string, unknown> };
  };

  assert.ok(
    document.openapi === "3.0.3" || document.openapi === "3.1.0",
    "OpenAPI version must be 3.0.3 or 3.1.0",
  );
  assert.equal(document.info?.title, "NIO Mate HTTP API");
  assert.equal(document.info?.version, "1.0.0");
  assert.match(document.info?.description ?? "", /app-server/);
  assert.match(document.info?.description ?? "", /docs\/contracts\/http-api\.md/);
  assert.ok(Array.isArray(document.servers) && document.servers.length >= 1);
  assert.ok(document.servers![0].url?.startsWith("http://127.0.0.1:"));
  assert.ok(document.paths && Object.keys(document.paths).length > 0);

  const schemas = document.components?.schemas ?? {};
  for (const name of [
    "ErrorEnvelope",
    "HealthResponse",
    "FetchLogSnapshot",
    "StorageFilesSnapshot",
    "TrayDashboard",
    "AnalyticsSummary",
    "Drive",
    "DrivePosition",
    "VehicleState",
    "SoftwareUpdate",
    "CarSettings",
    "GlobalSettings",
    "EnergySession",
    "EnergySample",
    "EnergySummary",
    "Geofence",
    "WelfareSnapshot",
    "BackupBundle",
    "StockWatchState",
    "VehiclePhotos",
    "AuthSlot",
    "QuickAuthResult",
    "ConfigResponse",
    "TriggerResponse",
  ]) {
    assert.ok(schemas[name], `missing component schema ${name}`);
  }
});

test("OpenAPI paths and methods match the documented app-server route inventory", () => {
  const document = JSON.parse(read(OPENAPI_REL)) as {
    paths?: Record<string, Record<string, any>>;
  };
  const expected = new Map<string, HttpMethod[]>();
  for (const route of APP_ROUTES) {
    if (route.openapi === false) continue;
    const key = normalizePath(route.path);
    assert.ok(!expected.has(key), `duplicate documented route ${route.path}`);
    expected.set(key, [...route.methods].sort() as HttpMethod[]);
  }

  const actual = new Map<string, HttpMethod[]>();
  for (const [route, item] of Object.entries(document.paths ?? {})) {
    const methods = Object.keys(item)
      .filter((key) => HTTP_METHODS.has(key))
      .sort() as HttpMethod[];
    assert.ok(methods.length > 0, `OpenAPI path ${route} has no operations`);
    actual.set(normalizePath(route), methods);
  }

  assert.deepEqual(
    [...actual.keys()].sort(),
    [...expected.keys()].sort(),
    "OpenAPI paths must exactly cover the documented app-server JSON routes",
  );
  for (const [route, methods] of expected) {
    assert.deepEqual(actual.get(route), methods, `methods mismatch for ${route}`);
  }
});

test("OpenAPI operations, path parameters and $ref values are structurally valid", () => {
  const document = JSON.parse(read(OPENAPI_REL)) as Record<string, any>;
  const paths = document.paths as Record<string, Record<string, any>>;

  for (const [route, item] of Object.entries(paths)) {
    const pathParams = (item.parameters ?? []) as Array<{ name?: string; in?: string; required?: boolean }>;
    const names = [...route.matchAll(/\{([^}]+)\}/g)].map((match) => match[1]);
    for (const method of Object.keys(item).filter((key) => HTTP_METHODS.has(key))) {
      const operation = item[method] as {
        responses?: Record<string, unknown>;
        parameters?: Array<{ name?: string; in?: string; required?: boolean }>;
      };
      const responses = operation.responses ?? {};
      assert.ok(Object.keys(responses).length > 0, `${method.toUpperCase()} ${route} needs responses`);
      assert.ok(
        Object.keys(responses).some((code) => code.startsWith("2")),
        `${method.toUpperCase()} ${route} needs a 2xx response`,
      );
      const opParams = operation.parameters ?? [];
      for (const name of names) {
        const parameter = [...pathParams, ...opParams].find((item) => item.in === "path" && item.name === name);
        assert.ok(parameter, `${method.toUpperCase()} ${route} must declare path param ${name}`);
        assert.equal(parameter.required, true, `path param ${name} on ${route} must be required`);
      }
    }
  }

  const resolve = (ref: string): unknown => {
    assert.ok(ref.startsWith("#/"), `only local refs are supported, got ${ref}`);
    let current: any = document;
    for (const rawPart of ref.slice(2).split("/")) {
      const part = rawPart.replace(/~1/g, "/").replace(/~0/g, "~");
      assert.ok(current && Object.hasOwn(current, part), `unresolved $ref ${ref}`);
      current = current[part];
    }
    return current;
  };
  const walk = (value: unknown): void => {
    if (Array.isArray(value)) {
      for (const child of value) walk(child);
      return;
    }
    if (!value || typeof value !== "object") return;
    const record = value as Record<string, unknown>;
    if (typeof record.$ref === "string") {
      assert.ok(resolve(record.$ref), `invalid $ref ${record.$ref}`);
    }
    for (const child of Object.values(record)) walk(child);
  };
  walk(document);
});

test("app-server source literals and path patterns match the documented route inventory", () => {
  const actual = extractAppServerRoutes();
  const documented = new Set(APP_ROUTES.map((route) => normalizePath(route.path)));
  assert.deepEqual(
    [...actual].sort(),
    [...documented].sort(),
    "app-server route literals/patterns drifted from the contract; update docs/contracts/http-api.md, the OpenAPI document and this inventory together",
  );
});

test("apps/session source literals, prefixes and sessionRoutes match the documented inventory", () => {
  const actual = extractSessionRoutes();
  const documented = new Set(SESSION_ROUTE_PATHS.map(normalizePath));
  assert.deepEqual(
    [...actual].sort(),
    [...documented].sort(),
    "apps/session routes drifted from the contract; update docs/contracts/http-api.md and this inventory together",
  );
});

test("docs/contracts/http-api.md covers every documented app-server and session route", () => {
  assert.ok(exists(DOC_REL), `${DOC_REL} must exist`);
  const doc = read(DOC_REL);
  const allPaths = [
    ...APP_ROUTES.map((route) => route.path),
    ...SESSION_ROUTE_PATHS,
  ];
  for (const route of allPaths) {
    if (route === "/") continue;
    assert.match(doc, routeMatchesDoc(route), `docs/contracts/http-api.md must mention ${route}`);
  }
  assert.match(doc, /index\.html/, "the static SPA fallback (index.html) must be documented");
});

test("documented body limits match the constants and inline expressions in source", () => {
  const appServer = read("scripts/app-server.ts");
  const stockWatch = read("scripts/stock-watch-api.ts");
  const envConfig = read("scripts/env-config-api.ts");
  const cardLayout = read("scripts/card-layout-api.ts");
  const vehiclePhotos = read("scripts/vehicle-photos.ts");
  const sessionServer = read("apps/session/server.ts");

  const readLimitDefault = /function readBodyLimited\(req: http\.IncomingMessage, limit = ([\d_]+)\)/.exec(appServer);
  assert.ok(readLimitDefault, "readBodyLimited default limit declaration not found");
  const backupBytes = evalByteExpression(readLimitDefault[1]);
  const backupFileCapMatch = /fs\.statSync\(file\)\.size <= ([\d_]+)/.exec(appServer);
  assert.ok(backupFileCapMatch, "backup export per-file size cap not found");
  const backupFileCap = evalByteExpression(backupFileCapMatch[1]);

  // 只匹配字面量字节表达式；readJsonObject 内部转发调用 readBodyLimited(req, limit) 的变量不算。
  const inlineBodyLimits = [...appServer.matchAll(/readBodyLimited\(req,\s*(\d[\d_\s*]*)\)/g)]
    .map((match) => evalByteExpression(match[1]))
    .sort((a, b) => a - b);
  const jsonObjectLimits = [...appServer.matchAll(/readJsonObject\(req,\s*(\d[\d_\s*]*)\)/g)]
    .map((match) => evalByteExpression(match[1]))
    .sort((a, b) => a - b);

  const constValue = (source: string, name: string): number => {
    const match = new RegExp(`const ${name} = ([^;]+);`).exec(source);
    assert.ok(match, `${name} declaration not found`);
    return evalByteExpression(match[1]);
  };
  const stockBytes = constValue(stockWatch, "MAX_STOCK_BODY_BYTES");
  const configBytes = constValue(envConfig, "MAX_CONFIG_BODY_BYTES");
  const layoutBytes = constValue(cardLayout, "MAX_LAYOUT_BODY_BYTES");
  const photoBytes = constValue(vehiclePhotos, "MAX_BYTES");
  const sessionLoginLimit = /size > (\d+)/.exec(sessionServer);
  assert.ok(sessionLoginLimit, "apps/session request body limit not found");
  const sessionLoginBytes = evalByteExpression(sessionLoginLimit[1]);

  assert.equal(backupBytes, 20_000_000);
  assert.equal(backupFileCap, 20_000_000);
  // quick-auth 1 MB + car-settings / global-settings 各 64 KB
  assert.deepEqual(inlineBodyLimits, [64 * 1024, 64 * 1024, 1024 * 1024]);
  // energy cost override + geofence create + geofence update 各 64 KB
  assert.deepEqual(jsonObjectLimits, [64 * 1024, 64 * 1024, 64 * 1024]);
  assert.equal(stockBytes, 512 * 1024);
  assert.equal(configBytes, 256 * 1024);
  assert.equal(layoutBytes, 64 * 1024);
  assert.equal(photoBytes, 12 * 1024 * 1024);
  assert.equal(sessionLoginBytes, 4096);

  const doc = read(DOC_REL);
  for (const bytes of [
    backupBytes,
    photoBytes,
    1024 * 1024,
    stockBytes,
    configBytes,
    layoutBytes,
    sessionLoginBytes,
  ]) {
    assert.ok(doc.includes(formatNumber(bytes)), `docs must state body limit ${formatNumber(bytes)} bytes`);
  }
  for (const name of [
    "readBodyLimited",
    "readJsonObject",
    "MAX_STOCK_BODY_BYTES",
    "MAX_CONFIG_BODY_BYTES",
    "MAX_LAYOUT_BODY_BYTES",
    "MAX_BYTES",
  ]) {
    assert.ok(doc.includes(name), `docs must cite source constant/helper ${name}`);
  }
});
