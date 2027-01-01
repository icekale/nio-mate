import assert from "node:assert/strict";
import test from "node:test";
import {
  ApiError,
  apiErrorMessage,
  createApi,
  extractServerMessage,
  linkCardForRoute,
  navigateTarget,
  newerApp,
  noteBlocks,
  renderDetailsPage,
  renderLegacyFallback,
  resolveRoute,
  saveInApp,
  socText,
  type ApiFetch,
  axisOf, axisTicks, consumption, dayTitle, distanceKm, driveAxis, driveEnds, energyTotals, shortAddress, driveInsights, driveSpeeds, fitView, matchesDrive, nearestIndex, recentDates, routeColors, sessionRows, askDriveDates, takeDriveDates, speedBands, speedShares, toCsv, toGpx, toWorld, updateChanges, type DriveLike, type TripEnergy } from "../apps/web/modules/core.js";

/* ---------- (a) resolveRoute ---------- */

test("resolveRoute 映射主路由、旧路由别名与未知路由", () => {
  assert.deepEqual(resolveRoute(""), { route: "energy", source: "energy" });
  assert.deepEqual(resolveRoute(null), { route: "energy", source: "energy" });
  assert.deepEqual(resolveRoute("   "), { route: "energy", source: "energy" });

  for (const route of ["energy", "drives", "states", "updates", "geofences", "settings"]) {
    assert.deepEqual(resolveRoute(route), { route, source: route }, route);
  }

  assert.deepEqual(resolveRoute("trips"), { route: "drives", source: "trips" });
  assert.deepEqual(resolveRoute("trends"), { route: "energy", source: "trends" });
  assert.deepEqual(resolveRoute("orders"), { route: "energy", source: "orders" });
  assert.deepEqual(resolveRoute("sync"), { route: "settings", source: "sync" });
  assert.deepEqual(resolveRoute("geo"), { route: "geofences", source: "geo" });
  assert.deepEqual(resolveRoute("log"), { route: "log", source: "log" });
  assert.deepEqual(resolveRoute("details"), { route: "details", source: "details" });
  assert.deepEqual(resolveRoute("checkin"), { route: "checkin", source: "checkin" });
  assert.deepEqual(resolveRoute("tasks"), { route: "tasks", source: "tasks" });
  assert.deepEqual(resolveRoute("account"), { route: "account", source: "account" });
  assert.deepEqual(resolveRoute("  trips  "), { route: "drives", source: "trips" });
  assert.deepEqual(resolveRoute("unknown-route"), { route: "energy", source: "energy" });
});

/* ---------- (b) api() wiring ---------- */

type FakeResponse = {
  ok?: boolean;
  status?: number;
  body?: unknown;
  invalidJson?: boolean;
};

function recordingFetch(response: FakeResponse) {
  const calls: Array<{ path: string; init?: RequestInit }> = [];
  const fetchImpl: ApiFetch = async (path, init) => {
    calls.push({ path, init });
    return {
      ok: response.ok ?? true,
      status: response.status ?? 200,
      json: async () => {
        if (response.invalidJson) throw new Error("invalid json");
        return response.body ?? {};
      },
    };
  };
  return { calls, fetchImpl };
}

function headersOf(init: RequestInit | undefined): Headers {
  assert(init?.headers instanceof Headers, "request headers should be a Headers instance");
  return init.headers;
}

async function captureApiError(run: () => Promise<unknown>): Promise<ApiError> {
  try {
    await run();
  } catch (error) {
    assert(error instanceof ApiError, "expected ApiError");
    return error;
  }
  assert.fail("expected API request to reject");
}

test("api() 附带 X-Vehicle、credentials，并在无 body 时不设置 Content-Type", async () => {
  const { calls, fetchImpl } = recordingFetch({ body: { ok: true, value: 42 } });
  const api = createApi({ vehicleKey: "VIN-123", fetchImpl });

  const data = await api("/api/energy-sessions", { headers: { Accept: "application/json" } });

  assert.deepEqual(data, { ok: true, value: 42 });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, "/api/energy-sessions");
  const init = calls[0].init;
  assert.equal(init?.credentials, "same-origin");
  assert.equal(init?.method, undefined);
  assert.equal(init?.body, undefined);
  const headers = headersOf(init);
  assert.equal(headers.get("X-Vehicle"), "VIN-123");
  assert.equal(headers.get("Accept"), "application/json");
  assert.equal(headers.has("Content-Type"), false);
});

test("api() 仅在 body != null 时设置 JSON Content-Type", async () => {
  const { calls, fetchImpl } = recordingFetch({ body: { ok: true } });
  const api = createApi({ vehicleKey: "VIN-9", fetchImpl });

  await api("/api/energy-sessions/1/cost", { method: "PUT", body: JSON.stringify({ cost: 12 }) });
  const putInit = calls[0].init;
  assert.equal(putInit?.method, "PUT");
  assert.equal(putInit?.body, '{"cost":12}');
  assert.equal(putInit?.credentials, "same-origin");
  const putHeaders = headersOf(putInit);
  assert.equal(putHeaders.get("X-Vehicle"), "VIN-9");
  assert.equal(putHeaders.get("Content-Type"), "application/json");

  await api("/api/geofences", { method: "POST", body: null });
  const nullBodyInit = calls[1].init;
  assert.equal(nullBodyInit?.credentials, "same-origin");
  assert.equal(headersOf(nullBodyInit).has("Content-Type"), false);

  await api("/api/geofences", { method: "POST", body: "" });
  assert.equal(headersOf(calls[2].init).has("Content-Type"), true);
});

test("api() 将非 2xx 状态映射为对应中文错误与 ApiError 状态", async () => {
  const cases: Array<{ status: number; body: unknown; message: string }> = [
    { status: 401, body: { ok: false, error: "unauthorized" }, message: "登录状态已失效，请重新登录" },
    { status: 403, body: { ok: false, error: "forbidden" }, message: "无权访问或请求被拒绝" },
    { status: 409, body: { ok: false, error: "conflict" }, message: "当前车辆已切换，请刷新页面" },
    { status: 404, body: { ok: false, error: "not_found" }, message: "未找到记录" },
    { status: 400, body: { ok: false, error: "费用必须是非负数字" }, message: "费用必须是非负数字" },
    { status: 400, body: { ok: false }, message: "请求内容格式不正确" },
    { status: 500, body: { ok: false, error: "internal_error" }, message: "服务暂时不可用，请稍后重试" },
    { status: 500, body: { ok: false }, message: "服务暂时不可用，请稍后重试" },
    { status: 500, body: { ok: false, error: "boom" }, message: "boom" },
    { status: 502, body: { ok: false, error: "amap_geocode_failed" }, message: "amap_geocode_failed" },
  ];

  for (const item of cases) {
    const { fetchImpl } = recordingFetch({ ok: false, status: item.status, body: item.body });
    const api = createApi({ vehicleKey: "VIN-1", fetchImpl });
    const error = await captureApiError(() => api("/api/test"));
    assert.equal(error.name, "ApiError");
    assert.equal(error.status, item.status, `status ${item.status}`);
    assert.equal(error.message, item.message, `status ${item.status}`);
  }
});

test("api() 将 HTTP 200 但 ok:false 的响应视为错误", async () => {
  const withMessage = recordingFetch({ ok: true, status: 200, body: { ok: false, error: "同步失败" } });
  const error = await captureApiError(() => createApi({ vehicleKey: "VIN", fetchImpl: withMessage.fetchImpl })("/api/x"));
  assert.equal(error.status, 200);
  assert.equal(error.message, "同步失败");

  const withoutMessage = recordingFetch({ ok: true, status: 200, body: { ok: false } });
  const fallback = await captureApiError(() =>
    createApi({ vehicleKey: "VIN", fetchImpl: withoutMessage.fetchImpl })("/api/x"));
  assert.equal(fallback.status, 200);
  assert.equal(fallback.message, "请求失败，请稍后重试");
});

test("api() 将网络异常映射为状态 0 的 ApiError", async () => {
  const fetchImpl: ApiFetch = async () => {
    throw new TypeError("fetch failed");
  };
  const error = await captureApiError(() => createApi({ vehicleKey: "VIN", fetchImpl })("/api/x"));
  assert.equal(error.status, 0);
  assert.equal(error.message, "网络连接失败，请稍后重试");
});

test("api() 忽略非 JSON 响应体并仍按状态码处理", async () => {
  const okFetch = recordingFetch({ invalidJson: true });
  const data = await createApi({ vehicleKey: "VIN", fetchImpl: okFetch.fetchImpl })("/api/x");
  assert.deepEqual(data, {});

  const failedFetch = recordingFetch({ ok: false, status: 500, invalidJson: true });
  const error = await captureApiError(() =>
    createApi({ vehicleKey: "VIN", fetchImpl: failedFetch.fetchImpl })("/api/x"));
  assert.equal(error.status, 500);
  assert.equal(error.message, "服务暂时不可用，请稍后重试");
});

test("extractServerMessage 只接受响应中的字符串 error 字段", () => {
  assert.equal(extractServerMessage({ error: "费用必须是非负数字" }), "费用必须是非负数字");
  assert.equal(extractServerMessage({ error: "" }), "");
  assert.equal(extractServerMessage({ error: 42 }), "");
  assert.equal(extractServerMessage({ message: "not-used" }), "");
  assert.equal(extractServerMessage({}), "");
  assert.equal(extractServerMessage(null), "");
  assert.equal(extractServerMessage(undefined), "");
  assert.equal(extractServerMessage("error"), "");
});

test("apiErrorMessage 覆盖各状态码与服务器消息回退", () => {
  assert.equal(apiErrorMessage(401, "ignored"), "登录状态已失效，请重新登录");
  assert.equal(apiErrorMessage(403, "ignored"), "无权访问或请求被拒绝");
  assert.equal(apiErrorMessage(409, "ignored"), "当前车辆已切换，请刷新页面");
  assert.equal(apiErrorMessage(404, "ignored"), "未找到记录");
  assert.equal(apiErrorMessage(400, "自定义错误"), "自定义错误");
  assert.equal(apiErrorMessage(400, ""), "请求内容格式不正确");
  assert.equal(apiErrorMessage(500, "internal_error"), "服务暂时不可用，请稍后重试");
  assert.equal(apiErrorMessage(500, "boom"), "boom");
  assert.equal(apiErrorMessage(0), "网络连接失败，请稍后重试");
  assert.equal(apiErrorMessage(502, "upstream"), "upstream");
  assert.equal(apiErrorMessage(502, ""), "请求失败，请稍后重试");
});

/* ---------- (c) navigateTarget + render path smoke test ---------- */

function installFakeGlobals(values: Record<string, unknown>): () => void {
  const target = globalThis as unknown as Record<string, unknown>;
  const saved = new Map<string, PropertyDescriptor | undefined>();
  for (const [key, value] of Object.entries(values)) {
    saved.set(key, Object.getOwnPropertyDescriptor(globalThis, key));
    Object.defineProperty(globalThis, key, { value, configurable: true, writable: true });
  }
  return () => {
    for (const [key, descriptor] of saved) {
      if (descriptor) Object.defineProperty(globalThis, key, descriptor);
      else delete target[key];
    }
  };
}

class FakeNode {
  parentNode: FakeNode | null = null;
  textContent = "";
  constructor(public readonly tagName: string) {}
}

class FakeText extends FakeNode {
  constructor(text: string) {
    super("#text");
    this.textContent = text;
  }
}

interface FakeEvent {
  type: string;
  [key: string]: unknown;
}

class FakeElement extends FakeNode {
  children: FakeNode[] = [];
  childNodes: FakeNode[];
  attributes = new Map<string, string>();
  dataset: Record<string, string> = {};
  className = "";
  hidden = false;
  value = "";
  checked = false;
  disabled = false;
  selected = false;
  required = false;
  open = false;
  listeners = new Map<string, Array<(event: FakeEvent) => void>>();

  constructor(tag: string) {
    super(tag.toUpperCase());
    this.childNodes = this.children;
  }

  append(...nodes: FakeNode[]): void {
    for (const node of nodes) {
      node.parentNode = this;
      this.children.push(node);
    }
  }

  replaceChildren(...nodes: FakeNode[]): void {
    this.children.length = 0;
    this.append(...nodes);
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, String(value));
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null;
  }

  addEventListener(type: string, listener: (event: FakeEvent) => void): void {
    const list = this.listeners.get(type) ?? [];
    list.push(listener);
    this.listeners.set(type, list);
  }

  dispatchEvent(event: FakeEvent): boolean {
    for (const listener of this.listeners.get(event.type) ?? []) listener(event);
    return true;
  }
}

interface FakeClickEvent extends FakeEvent {
  defaultPrevented: boolean;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  button: number;
  preventDefault(): void;
}

function clickEvent(): FakeClickEvent {
  const event: FakeClickEvent = {
    type: "click",
    defaultPrevented: false,
    metaKey: false,
    ctrlKey: false,
    shiftKey: false,
    altKey: false,
    button: 0,
    preventDefault() {
      event.defaultPrevented = true;
    },
  };
  return event;
}

const fakeDocument = {
  createElement: (tag: string) => new FakeElement(tag),
  createElementNS: (_ns: string, tag: string) => new FakeElement(tag),
  createTextNode: (text: string) => new FakeText(String(text)),
};

function findAll(root: FakeNode, predicate: (node: FakeNode) => boolean): FakeNode[] {
  const result: FakeNode[] = [];
  const stack: FakeNode[] = [root];
  while (stack.length) {
    const node = stack.pop();
    if (!node) continue;
    if (predicate(node)) result.push(node);
    if (node instanceof FakeElement) {
      for (let index = node.children.length - 1; index >= 0; index -= 1) stack.push(node.children[index]);
    }
  }
  return result;
}

test("navigateTarget 在 iframe 中导航父窗口，独立/跨域时回退到当前窗口", () => {
  const parentLocation = { hash: "#details" };
  const frameLocation = { hash: "#details" };
  const embedded = { parent: { location: parentLocation }, location: frameLocation };
  assert.equal(navigateTarget("#energy", embedded), "parent");
  assert.equal(parentLocation.hash, "#energy");
  assert.equal(frameLocation.hash, "#details");

  const standaloneLocation = { hash: "#details" };
  const standalone: Record<string, unknown> = { location: standaloneLocation };
  standalone.parent = standalone;
  assert.equal(navigateTarget("settings", standalone), "self");
  assert.equal(standaloneLocation.hash, "#settings");

  const fallbackLocation = { hash: "#details" };
  const blockedParent = {
    get location(): never {
      throw new Error("SecurityError");
    },
  };
  const crossOrigin = { parent: blockedParent, location: fallbackLocation };
  assert.equal(navigateTarget("#drives", crossOrigin), "self");
  assert.equal(fallbackLocation.hash, "#drives");
});

test("renderDetailsPage 与 renderLegacyFallback 渲染链接卡片并经由父窗口导航", () => {
  const parentLocation = { hash: "#details" };
  const frameLocation = { hash: "#details" };
  const fakeWindow = { parent: { location: parentLocation }, location: frameLocation };
  const restore = installFakeGlobals({
    document: fakeDocument,
    Node: FakeNode,
    window: fakeWindow,
  });

  try {
    const container = new FakeElement("main");
    renderDetailsPage({ container });

    const page = container.children[0];
    assert.ok(page instanceof FakeElement);
    assert.equal(page.className, "page");
    assert.deepEqual(
      findAll(page, node => node.tagName === "H1" || node.tagName === "H2").map(node => node.textContent),
      ["车辆详情", "模块视图调整"],
    );
    const anchors = findAll(page, node => node.tagName === "A") as FakeElement[];
    assert.deepEqual(
      anchors.map(anchor => anchor.getAttribute("href")),
      ["#energy", "#drives", "#states", "#settings"],
    );
    assert.deepEqual(
      anchors.map(anchor => anchor.className),
      ["btn primary", "btn", "btn", "btn"],
    );
    assert.deepEqual(
      anchors.map(anchor => anchor.textContent),
      ["查看能源记录", "查看行程", "查看车辆状态", "打开设置"],
    );

    const detailsClick = clickEvent();
    anchors[1].dispatchEvent(detailsClick);
    assert.equal(detailsClick.defaultPrevented, true);
    assert.equal(parentLocation.hash, "#drives");
    assert.equal(frameLocation.hash, "#details");

    const legacyContainer = new FakeElement("main");
    renderLegacyFallback({ container: legacyContainer }, "checkin");
    const legacyPage = legacyContainer.children[0];
    assert.ok(legacyPage instanceof FakeElement);
    assert.deepEqual(
      findAll(legacyPage, node => node.tagName === "H1" || node.tagName === "H2").map(node => node.textContent),
      ["积分签到", "模块视图调整"],
    );
    const legacyAnchors = findAll(legacyPage, node => node.tagName === "A") as FakeElement[];
    assert.deepEqual(
      legacyAnchors.map(anchor => anchor.getAttribute("href")),
      ["#energy", "#settings"],
    );
    assert.deepEqual(
      legacyAnchors.map(anchor => anchor.className),
      ["btn primary", "btn"],
    );

    const legacyClick = clickEvent();
    legacyAnchors[0].dispatchEvent(legacyClick);
    assert.equal(legacyClick.defaultPrevented, true);
    assert.equal(parentLocation.hash, "#energy");
    assert.equal(frameLocation.hash, "#details");

    const checkinSpec = linkCardForRoute("checkin");
    assert.equal(checkinSpec.title, "积分签到");
    assert.equal(checkinSpec.message?.includes("积分签到"), true);
    assert.deepEqual(checkinSpec.links, [["前往能源", "#energy", true], ["打开设置", "#settings"]]);

    const tasksSpec = linkCardForRoute("tasks");
    assert.equal(tasksSpec.title, "自动任务");
    assert.equal(tasksSpec.message?.includes("自动任务"), true);
    assert.deepEqual(tasksSpec.links, [["前往能源", "#energy", true], ["打开设置", "#settings"]]);
  } finally {
    restore();
  }
});

test("CSV export quotes text and never lets a note run as a formula", () => {
  assert.equal(
    toCsv([["备注", "里程"], ['=HYPERLINK("x")', -1.5], ["家,公司\n第二行", null]]),
    '\ufeff备注,里程\r\n"\'=HYPERLINK(""x"")",-1.5\r\n"家,公司\n第二行",\r\n',
  );
});

/* ---------- 行程分析 ---------- */

test("行程速度按相邻采样计算，重复时间的采样不产生无穷大", () => {
  const at = (minute: number, lat: number) => ({ sampledAt: minute * 60_000, lat, lng: 121.5 });
  // 0.01 度纬度约 1.11 km，一分钟走完约 67 km/h
  const speeds = driveSpeeds([at(0, 31), at(1, 31.01), at(1, 31.01), at(3, 31.01)]);
  assert.deepEqual(speeds.map(row => [row.sampledAt / 60_000, Math.round(row.speed)]), [[0.5, 67], [2, 0]]);
});

test("速度分布按时间计算，不按采样次数", () => {
  const at = (minute: number, lat: number) => ({ sampledAt: minute * 60_000, lat, lng: 121 });
  // 堵了 6 分钟，然后约 67 km/h 开了 2 分钟
  const shares = speedShares([at(0, 31), at(6, 31), at(7, 31.01), at(8, 31.02)]);
  assert.deepEqual(shares.map(row => [row.label, row.minutes, row.share]), [["0–20", 6, 0.75], ["40–80", 2, 0.25]]);
  assert.deepEqual(speedShares([at(0, 31)]), []);
  // 蔚来的轨迹带车速，不用按距离算
  const measured = [[0, 50], [1, 70], [2, 10], [3, 0]].map(([minute, speed]) => ({ ...at(minute, 31), speed, height: 12 }));
  assert.deepEqual(driveSpeeds(measured).map(row => row.speed), [50, 70, 10, 0]);
  assert.deepEqual(speedShares(measured).map(row => [row.label, row.minutes]), [["0–20", 1], ["40–80", 2]]);
  // 合并过的行程，过夜的时间不算；没有信号但在往前开的要算
  const night = [[0, 31, 90], [1, 31.01, 90], [600, 31.01, 90], [601, 31.02, 90], [641, 31.42, 90]].map(([minute, lat, speed]) => ({ ...at(minute, lat), speed }));
  assert.deepEqual(speedShares(night).map(row => [row.label, row.minutes]), [["80–120", 42]]);
  // 知道每一段的起止时，停 20 分钟换电也不算慢慢开
  const swap = [[0, 31], [1, 31.02], [21, 31.02], [22, 31.04]].map(([minute, lat]) => at(minute, lat));
  const legs = [{ startAt: 0, endAt: 60_000 }, { startAt: 21 * 60_000, endAt: 22 * 60_000 }];
  assert.deepEqual(speedShares(swap, legs).map(row => [row.label, row.minutes]), [["120 以上", 2]]);
  assert.ok(toGpx([{ name: "", drive: {}, positions: measured }])!.text.includes("<ele>12</ele>"));
});

test("行程看点只和自己的历史比较，数据不足时不下结论", () => {
  const drive = (id: string, extra: Partial<DriveLike> = {}): DriveLike => ({
    id, distanceKm: 20, durationMin: 30, startSoc: 80, endSoc: 76, energyKwh: 3, avgSpeedKmh: 40, outsideTempAvg: 20,
    startLat: 31, startLng: 121, endLat: 31.2, endLng: 121, ...extra,
  });
  const labels = (item: DriveLike, all: DriveLike[]) => driveInsights(item, all).map(row => row.label);
  const usual = Array.from({ length: 5 }, (_, i) => drive("d" + i));
  const costly = drive("x", { energyKwh: 4.5, outsideTempAvg: -2, durationMin: 42 });
  assert.equal(consumption(usual[0]), 15);
  assert.equal(consumption(drive("short", { distanceKm: 3 })), null);
  assert.deepEqual(labels(costly, usual.slice(0, 1)), ["低温"]);
  assert.deepEqual(labels(costly, usual), ["费电", "低温", "常走路线"]);
  assert.match(driveInsights(costly, usual)[0].text, /高 50%，可能与低温有关/);
  assert.match(driveInsights(costly, usual)[2].text, /共走过 6 次，平时约 30 分钟，这次多用 12 分钟/);
  assert.deepEqual(labels(drive("eco", { energyKwh: 2, startLat: 35 }), usual), ["省电"]);
});

test("the end of a charge counts from the sample and is left out without one", async () => {
  const { chargeEnd } = await import("../apps/web/modules/core.js");
  const sampledAt = Date.parse("2026-12-26T23:28:19+08:00");
  assert.equal(chargeEnd(true, 291, sampledAt), "04:19，约 4 小时 51 分钟");
  assert.equal(chargeEnd(true, 25, sampledAt), "23:53，约 25 分钟");
  assert.equal(chargeEnd(false, 291, sampledAt), "");
  assert.equal(chargeEnd(true, 0, sampledAt), "");
  assert.equal(chargeEnd(true, null, sampledAt), "");
});

test("a route fits its map and every stretch is colored by its own speed", () => {
  const at = (minute: number, lat: number) => ({ sampledAt: minute * 60_000, lat, lng: 121.5 });
  // 约 11 km/h，然后约 67 km/h
  const way = [at(0, 31.2), at(6, 31.21), at(12, 31.27), at(18, 31.33)];
  const world = way.map(({ lat, lng }) => toWorld(lat, lng));
  const view = fitView(world, 640, 360);
  for (const point of world) {
    const [x, y] = [(point.x - view.x) * 256 * 2 ** view.zoom + 320, (point.y - view.y) * 256 * 2 ** view.zoom + 180];
    assert.ok(x >= 34 && x <= 606 && y >= 34 && y <= 326);
  }
  // 速度相同的连续几段合成一条
  const { runs, legend } = routeColors(way);
  assert.deepEqual(legend.map(item => item.label), ["0–20", "40–80"]);
  assert.deepEqual(runs.map(({ from, to }) => [from, to]), [[0, 1], [1, 3]]);
  assert.notEqual(runs[0].color, runs[1].color);
  // 按辅助驾驶上色：自己开，再用高速 NOP+
  const nop = routeColors([at(0, 31.2), { ...at(6, 31.21), assist: 0 }, { ...at(12, 31.27), assist: 3 }], "assist");
  assert.deepEqual(nop.legend.map(item => item.label), ["自己开", "高速 NOP+"]);
  assert.equal(nop.runs.length, 2);
});

test("曲线的横轴跳过中途停着的时间，位置和时间来回换算不变", () => {
  const at = (minute: number, lat: number) => ({ sampledAt: minute * 60_000, lat, lng: 121 });
  // 开 10 分钟，停一夜，再开 30 分钟
  const axis = driveAxis([at(0, 31), at(10, 31.1), at(600, 31.1), at(630, 31.4)], 0, 630 * 60_000);
  assert.equal(axis.stretches.length, 2);
  assert.deepEqual([0, 10, 300, 600, 630].map(minute => axis.at(minute * 60_000)), [0, 0.25, 0.25, 0.25, 1]);
  assert.deepEqual([0, 0.125, 0.5, 1].map(place => axis.time(place) / 60_000), [0, 5, 610, 630]);
  // 隧道里没有信号但在往前开的不算停车
  assert.equal(driveAxis([at(0, 31), at(40, 31.5)], 0, 40 * 60_000).stretches.length, 1);
  const list = [at(0, 31), at(1, 31), at(5, 31)];
  assert.deepEqual([-1, 0.4, 0.6, 2.9, 3.1, 9].map(minute => nearestIndex(list, minute * 60_000)), [0, 0, 1, 1, 2, 2]);
  assert.equal(nearestIndex(list.slice(0, 1), 9), 0);
});

test("纵轴刻度整齐，最低和最高的读数都在里面", () => {
  for (const [low, high] of [[0, 60], [-51, 39], [8, 48], [70.7, 74.7], [0, 1], [-3, 180], [12, 2400], [5, 5]]) {
    const ticks = axisTicks(low, high);
    assert.ok(ticks[0] <= low && ticks[ticks.length - 1] >= high && ticks.length >= 3 && ticks.length <= 4, `${low}–${high}: ${ticks}`);
  }
  assert.deepEqual([axisTicks(0, 60), axisTicks(-51, 39), axisTicks(0, 132)], [[0, 30, 60], [-60, 0, 60], [0, 50, 100, 150]]);
});

test("行程标题不写省市区，跨城市时带上城市，围栏名称优先", () => {
  assert.equal(driveEnds({}), null);
  assert.deepEqual(driveEnds({ startPlace: "家", startAddress: "上海市示例区示例路 1 号", endAddress: "上海市样本区样本公园东门" }), ["家", "样本公园东门"]);
  assert.deepEqual(driveEnds({ startAddress: "上海市示例区示例路 1 号", endAddress: "浙江省杭州市示例区示例商场" }), ["上海 · 示例路 1 号", "杭州 · 示例商场"]);
  assert.deepEqual(driveEnds({ endAddress: "某某方向示例服务区" }), ["其他地点", "某某方向示例服务区"]);
});

test("快捷日期包括今天，列表的日期标题写今天、昨天和往年", () => {
  assert.deepEqual(recentDates("7", "2026-01-03"), { from: "2025-12-28", to: "" });
  assert.deepEqual(recentDates("year", "2026-12-31"), { from: "2026-01-01", to: "" });
  assert.deepEqual(recentDates("", "2026-12-31"), { from: "", to: "" });
  assert.equal(dayTitle("2026-12-31", "2026-12-31"), "今天 · 12 月 31 日 周四");
  assert.equal(dayTitle("2025-12-31", "2026-01-01"), "昨天 · 2025 年 12 月 31 日 周三");
  assert.equal(dayTitle("2026-12-29", ""), "2026 年 12 月 29 日 周二");
});

test("围栏选点：地图上移动多少，坐标就移动多少，换算来回不走样", async () => {
  const { fromWorld, metersToPixels } = await import("../apps/web/modules/core.js");
  const start = { lat: 31.2, lng: 121.5 };
  const world = toWorld(start.lat, start.lng);
  const back = fromWorld(world.x, world.y);
  assert.ok(distanceKm(start.lat, start.lng, back.lat, back.lng) < 0.002);
  // 16 级地图上，向右拖过 500 米对应的像素
  const moved = fromWorld(world.x + metersToPixels(500, start.lat, 16) / (256 * 2 ** 16), world.y);
  assert.ok(Math.abs(distanceKm(start.lat, start.lng, moved.lat, moved.lng) - 0.5) < 0.01);
});

test("GPX 每次行程一条轨迹，名称转义，补上离采样较远的起终点，没有轨迹的不写入", () => {
  const at = (minute: number, lat: number) => ({ sampledAt: Date.UTC(2026, 2, 1, 4, minute), lat, lng: 121.5 });
  const gpx = toGpx([
    { name: "家 & <公司>", drive: { startLat: 31, startLng: 121.5, endLat: 31.0201, endLng: 121.5 }, positions: [at(0, 31.01), at(1, 31.02)] },
    { name: "没有轨迹", drive: { startLat: null, startLng: null }, positions: [] },
  ])!;
  assert.equal(gpx.count, 1);
  assert.ok(gpx.text.includes("<name>家 &amp; &lt;公司&gt;</name>"));
  assert.deepEqual([...gpx.text.matchAll(/<trkpt lat="([\d.]+)" lon="121.5">(<time>[^<]+<\/time>)?/g)].map(row => [row[1], row[2] ?? null]), [
    ["31", null], ["31.01", "<time>2026-03-01T04:00:00.000Z</time>"], ["31.02", "<time>2026-03-01T04:01:00.000Z</time>"],
  ]);
  assert.equal(toGpx([{ name: "", drive: {}, positions: [at(0, 31)] }]), null);
});

test("分享图片默认不带地点、路线和花费，勾选后才有", async () => {
  const { chargePoster, drivePoster } = await import("../apps/web/modules/poster.js");
  const at = (minute: number, lat: number) => ({ sampledAt: Date.UTC(2026, 2, 1, 4, minute), lat, lng: 121.5 });
  const drive = { startAt: Date.UTC(2026, 2, 1, 4), distanceKm: 20, durationMin: 85, startSoc: 80, endSoc: 76, energyKwh: 3, avgSpeedKmh: 40,
    startLat: 31, startLng: 121.5, endLat: 31.02, endLng: 121.5, startPlace: "家", endAddress: "示例路 1 号" };
  const positions = [at(0, 31), at(1, 31.005), at(2, 31.01), at(3, 31.02)];
  const plain = drivePoster(drive, positions);
  assert.equal(plain.title, "行驶 20 km");
  assert.deepEqual(plain.figures.map(row => row.value), ["1 小时 25 分", "40 km/h", "80% → 76%", "15 kWh"]);
  assert.equal(plain.curve?.points.length, 3);
  assert.deepEqual([plain.lines, plain.path], [[], null]);
  assert.doesNotMatch(JSON.stringify(plain), /家|示例路|31\.0|121\.5/);
  assert.deepEqual(drivePoster(drive, positions, { places: true }).lines, ["从 家", "到 示例路 1 号"]);
  assert.equal(drivePoster(drive, positions, { route: true }).path?.length, 4);

  const charge = { startAt: Date.UTC(2026, 2, 1, 4), durationMin: 60, energyKwh: 7, startSoc: 50, endSoc: 60, maxPowerW: 7200, cost: 2.66, geofenceName: "家" };
  assert.doesNotMatch(JSON.stringify(chargePoster(charge, [])), /家|2\.66/);
  assert.match(JSON.stringify(chargePoster(charge, [], { cost: true, places: true })), /¥2\.66.*在 家/);
});

test("粘贴的更新内容分成标题和条目", () => {
  const text = "智能座舱：\r\n\r\n1. 新增语音打断\n2、优化 3.5 英寸屏显示\n【智能驾驶】\n领航更顺畅\n• 修复已知问题\n3.5.5 版本说明";
  assert.deepEqual(noteBlocks(text), [
    { kind: "heading", text: "智能座舱" },
    { kind: "item", text: "新增语音打断" },
    { kind: "item", text: "优化 3.5 英寸屏显示" },
    { kind: "heading", text: "智能驾驶" },
    { kind: "item", text: "领航更顺畅" },
    { kind: "item", text: "修复已知问题" },
    { kind: "item", text: "3.5.5 版本说明" },
  ]);
  assert.deepEqual(noteBlocks("本次更新带来多项优化。"), [{ kind: "text", text: "本次更新带来多项优化。" }]);
  assert.deepEqual(noteBlocks(null), []);
  // 自动读取的公告：标题分级，标题下的说明不当成条目
  assert.deepEqual(noteBlocks("# 智能座舱\n全维度智能\n### 新增\n• 3档跟车距离"), [
    { kind: "heading", text: "智能座舱", level: 1 },
    { kind: "text", text: "全维度智能" },
    { kind: "heading", text: "新增", level: 3 },
    { kind: "item", text: "3档跟车距离" },
  ]);
});

test("电量最多显示一位小数，没有读数时显示横线", () => {
  assert.deepEqual([55.71, 80, 99.96, 0, null, undefined].map(socText), ["55.7", "80", "100", "0", "—", "—"]);
});

test("升级前后按相同车速比较行驶用电，车速分档不算里程太少的", () => {
  const DAY = 86_400_000;
  const at = Date.parse("2026-10-01T00:00:00+08:00");
  // 升级前多跑市区，升级后多跑快速路；同样的车速下行驶都少用一成，但开了暖风，行驶只占八成
  const trip = (day: number, slow: number, fast: number, factor: number, driving = 100): TripEnergy => {
    const used = factor / driving * 100;
    const speeds = { 20: { km: slow, kwh: slow * 0.2 * used }, 80: { km: fast, kwh: fast * 0.15 * used } };
    return { startAt: at + day * DAY, endAt: at + day * DAY + 3600_000, distanceKm: slow + fast, kwh: speeds[20].kwh + speeds[80].kwh, driving, speeds };
  };
  const trips = [...Array(10).keys()].flatMap(i => [trip(i + 1, 5, 25, 0.9, 80), trip(-i - 2, 25, 5, 1), trip(-i - 40, 30, 0, 3)]);
  const updates = [{ version: "新", name: null, at }, { version: "旧", name: null, at: at - 200 * DAY }];
  const [change, ...none] = updateChanges({ trips, updates }, at + 20 * DAY);
  assert.deepEqual([change.version, change.before.trips, change.after.trips, none.length], ["新", 10, 10, 0]);
  assert.ok(Math.abs(change.before.per100 - 19.1667) < 0.001 && Math.abs(change.after.per100 - 17.8125) < 0.001);
  assert.ok(Math.abs(change.sameSpeed! + 10) < 0.001);
  // 刚升级，行程还不够
  assert.deepEqual(updateChanges({ trips, updates }, at + 3 * DAY), []);

  const bands = speedBands([...trips, { ...trip(1, 0, 0, 1), speeds: { 120: { km: 12, kwh: 4 } } }], at);
  assert.deepEqual(bands.map(band => [band.from, band.to, Math.round(band.km), Math.round(band.per100 * 10) / 10]), [[20, 40, 50, 22.5], [80, 100, 250, 16.9]]);
});

test("在安卓应用里保存大文件：分段交给应用，拼起来与原文件相同", async () => {
  const bytes = Uint8Array.from({ length: 1_300_001 }, (_, i) => i * 7);
  const parts: Buffer[] = [];
  const calls: unknown[] = [];
  const app = {
    beginSave: (...file: string[]) => { calls.push(file); return 5; },
    writeSave: (id: number, base64: string) => { assert.equal(id, 5); parts.push(Buffer.from(base64, "base64")); },
    endSave: (id: number) => { calls.push(id); },
  };
  await saveInApp("备份.json", new Blob([bytes], { type: "application/json" }), app);
  assert.deepEqual(calls, [["备份.json", "application/json"], 5]);
  assert.ok(parts.length > 1 && Buffer.concat(parts).equals(bytes));
  assert.equal(saveInApp("备份.json", new Blob()), null);
});

test("安卓应用比服务器或最新发布旧才提示，不会回答版本号的也算旧，浏览器里不提示", () => {
  const app = (version: string) => ({ version: () => version });
  assert.equal(newerApp("2.13.0", undefined, app("2.9.1")), "2.13.0");
  assert.equal(newerApp("2.13.0", "2.14.0", app("2.13.0")), "2.14.0");
  assert.equal(newerApp("2.13.0", undefined, app("2.13.0")), "");
  assert.equal(newerApp("2.9.1", undefined, app("2.13.0")), "");
  assert.equal(newerApp("2.13.0", undefined, {}), "2.13.0");
  assert.equal(newerApp("2.13.0", "2.14.0"), "");
});

test("行程按地点、里程、车速和电耗筛选，没有耗电记录的不算符合电耗条件", () => {
  const drive = (id: string, distanceKm: number, durationMin: number, energyKwh: number | null, startPlace: string, endAddress: string): DriveLike =>
    ({ id, distanceKm, durationMin, energyKwh, startPlace, endAddress, fromNio: true });
  const drives = [drive("通勤", 20, 40, 3, "家", "上海市某区 A 园区"), drive("高速", 200, 120, 40, "公司", "杭州市某站"), drive("旧", 30, 30, null, "家", "杭州市某站")];
  const found = (filter: Parameters<typeof matchesDrive>[1]) => drives.filter(item => matchesDrive(item, filter)).map(item => item.id);
  assert.deepEqual(found({ text: "", km: ["", ""] }), ["通勤", "高速", "旧"]);
  assert.deepEqual(found({ text: "家 杭州" }), ["旧"]);
  assert.deepEqual(found({ text: "a 园" }), ["通勤"]);
  assert.deepEqual(found({ km: ["25", "200"] }), ["高速", "旧"]);
  assert.deepEqual(found({ speed: ["60", ""] }), ["高速", "旧"]);
  assert.deepEqual(found({ per100: ["", "16"] }), ["通勤"]);
});

test("补能合计：换来的电池少了电不倒扣，不知道费用的不算进均价，免费的按 0 元", () => {
  const session = (kind: string, energyKwh: number | null, cost: number | null, durationMin: number | null = null) => ({ kind, energyKwh, cost, durationMin });
  const total = energyTotals([
    session("charge", 20, 10, 60), session("charge", 40, null), session("swap", 50, 0, 5), session("swap", -1.5, 30, 5), session("swap", null, 90),
  ]);
  assert.deepEqual([total.count, total.energy, total.cost, total.minutes], [5, 110, 130, 70]);
  assert.deepEqual(total.charge, { count: 2, energy: 60, cost: 10, minutes: 60 });
  assert.deepEqual(total.swap, { count: 3, energy: 50, cost: 120, minutes: 10 });
  assert.equal(total.average, 10 / 70);
  assert.equal(energyTotals([session("charge", 40, null)]).average, null);
  assert.equal(energyTotals([]).count, 0);
  const withGuess = energyTotals([session("charge", 20, 10), { ...session("charge", 60, 30), source: "trips" }]);
  assert.deepEqual([withGuess.count, withGuess.charge.count, withGuess.guessed, withGuess.energy, withGuess.cost, withGuess.average], [1, 1, 1, 80, 40, 0.5], "推算的只算电量和费用");
});

test("只有一段的横轴，两头以外的时间落在边上", () => {
  const axis = axisOf([{ from: 100, to: 300 }]);
  assert.deepEqual([50, 100, 200, 300, 400].map(time => axis.at(time)), [0, 0, 0.5, 1, 1]);
  assert.deepEqual([0, 0.5, 1].map(place => axis.time(place)), [100, 200, 300]);
});

test("短地址写城市和地点，拆不开时原样返回", () => {
  assert.equal(shortAddress("江苏省苏州市示例区示例路 1 号"), "苏州 · 示例路 1 号");
  assert.equal(shortAddress("某某方向示例服务区"), "某某方向示例服务区");
});

test("补能记录导出：每行和列名对得上，不知道费用的留空而不是 0", () => {
  const session = { endAt: null, durationMin: null, startSoc: 20, endSoc: 80, energyKwh: 45, stationName: null, geofenceName: "家", address: "某路 1 号", notes: null };
  const [names, ...rows] = sessionRows([
    { ...session, kind: "charge", source: "trips", energySource: "soc_delta", startAt: 1, endAt: 2, cost: 20.5, costSource: "geofence" },
    { ...session, kind: "swap", source: "swap_order", energySource: "trips", startAt: 3, stationName: "某换电站", cost: null, costSource: "none" },
    { ...session, kind: "swap", source: "merged", energySource: "soc_delta", startAt: 4, cost: 0, costSource: "order" },
    { ...session, kind: "swap", source: "swap_order", energySource: "none", startAt: 5, endSoc: null, energyKwh: null, cost: 10, costSource: "order" },
    { ...session, kind: "swap", source: "swap_order", energySource: "order", startAt: 6, startSoc: null, endSoc: null, energyKwh: -1.3, cost: 0, costSource: "order" },
  ], at => "t" + at);
  const table = rows.map(row => Object.fromEntries(names.map((name, i) => [name, row[i]])));
  assert.ok(rows.every(row => row.length === names.length));
  assert.deepEqual([table[0]["类型"], table[0]["地点"], table[0]["费用（元）"], table[0]["费用来源"], table[0]["来源"], table[0]["结束时间"]], ["充电", "家", 20.5, "按围栏电价估算", "按行程推算", "t2"]);
  assert.deepEqual([table[1]["类型"], table[1]["地点"], table[1]["费用（元）"], table[1]["费用来源"], table[1]["来源"], table[1]["结束时间"]], ["换电", "某换电站", null, "", "换电订单", ""]);
  assert.deepEqual(table.map(row => row["电量依据"]), ["蔚来行程记录", "蔚来行程记录", "SOC 差值估算", "", "蔚来换电订单"]);
  assert.equal(table[2]["来源"], "合并记录");
  assert.deepEqual(table.map(row => row["充入电量（kWh）"]), [45, 45, 45, null, -1.3]);
});

test("从统计打开某个月的行程时只筛选一次，以后再打开不受影响", () => {
  const kept = new Map<string, string>();
  Object.defineProperty(globalThis, "sessionStorage", { configurable: true, value: {
    getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => kept.set(key, value), removeItem: (key: string) => kept.delete(key),
  } });
  assert.deepEqual(takeDriveDates(), {});
  askDriveDates("2026-10-01", "2026-10-31");
  assert.deepEqual(takeDriveDates(), { range: "custom", from: "2026-10-01", to: "2026-10-31" });
  assert.deepEqual(takeDriveDates(), {});
});
