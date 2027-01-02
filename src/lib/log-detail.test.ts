import assert from "node:assert/strict";
import test from "node:test";
import { entryHasDetail, formatLogDetailRows, formatRawJson, resolveEntryDetail, type FetchLogEntry } from "./fetch-log";

const entry = (id: number, more: Partial<FetchLogEntry>): FetchLogEntry => ({ id: String(id), at: id, slot: "vehicle", level: "info", message: "", detail: null, ...more });
const shown = (detail: Record<string, unknown>) => Object.fromEntries(formatLogDetailRows(detail).map(({ label, value }) => [label, value]));

test("福利检查出错时写出每一项错误，和已经做到的", () => {
  const rows = shown({ kind: "welfare", result: "error", checkedIn: true, continuousDays: 5, tasks: [{ title: "看文章", status: "进行中", reward: "10 积分" }], actions: ["已签到"], errors: ["萤光赛季：读不到", "领奖失败"] });
  assert.equal(rows["结果"], "异常");
  assert.equal(rows["没有成功"], "萤光赛季：读不到 · 领奖失败");
  assert.equal(rows["今日签到"], "已签到");
  assert.equal(rows["进行中任务"], "看文章（进行中 · 10 积分）");
  assert.equal(shown({ kind: "welfare", result: "error", reason: "登录已失效" })["失败原因"], "登录已失效");
});

test("车况日志写状态的名称和本地时间，不写编号和 UTC 时间", () => {
  // 和 crates/nio-mated/src/vehicle_log.rs 写的一样
  const rows = shown({ kind: "vehicle", result: "success", resultCode: "success", sampleTime: "2027-01-02T03:04:05Z", socPercent: 0, rangeKm: { standard: 400, actual: 310 }, mileageKm: 15871, location: { lat: 36.6, lng: 117.1, address: null }, temperature: { insideC: 20, outsideC: null }, vehicleState: 2, chargeState: 0 });
  const local = new Date("2027-01-02T03:04:05Z");
  assert.ok(rows["采样时间"].includes(`${String(local.getHours()).padStart(2, "0")}:04:05`), rows["采样时间"]);
  assert.equal(rows["车辆状态"], "已驻车");
  assert.equal(rows["充电状态"], "未充电");
  assert.equal(rows["电量"], "0%");
  assert.equal(rows["坐标"], "36.6, 117.1");
  assert.equal(rows["温度"], "车内 20°C / 车外 —°C");
});

test("「开始拉取」点开是后来的结果；没有内容的不能点", () => {
  const start = entry(1, { message: "车辆 · 开始拉取…" });
  const done = entry(3, { level: "success", message: "采样 62%", detail: { kind: "vehicle" } });
  const other = entry(2, { slot: "welfare", level: "error", detail: { kind: "welfare" } });
  assert.deepEqual(resolveEntryDetail(start, [done, other, start], 2), { kind: "vehicle", pairedMessage: "采样 62%" });
  // 签到的结果没有详情，以前能点，点了却什么都没有
  const signing = entry(1, { slot: "checkin", message: "签到 · 开始拉取…" });
  const signed = entry(2, { slot: "checkin", level: "success", message: "已签到" });
  assert.equal(entryHasDetail(signing, [signed, signing], 1, { checkin: false }), false);
  assert.equal(resolveEntryDetail(signing, [signing], 0, { checkin: true })?.result, "pending");
  assert.equal(entryHasDetail(entry(1, { message: "开机" }), [], 0), false);
});

test("截断的响应写明原来多大", () => {
  assert.equal(formatRawJson({ _truncated: true, message: "太长", originalSizeChars: 1200, preview: "{" }), "太长 （原始约 1,200 字符）\n\n{");
  assert.equal(formatRawJson({ a: 1 }), '{\n  "a": 1\n}');
  assert.equal(formatRawJson(null), "");
});
