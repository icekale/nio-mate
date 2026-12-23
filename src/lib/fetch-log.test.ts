import assert from "node:assert/strict";
import test from "node:test";
import { logMessageBody, SLOT_LABELS } from "./fetch-log";

test("strips the slot label prefix already shown by the log row", () => {
  assert.equal(logMessageBody("stock_watch", "库存 · 开始检查…"), "开始检查…");
  assert.equal(logMessageBody("vehicle", "车辆 · 开始拉取…"), "开始拉取…");
  assert.equal(logMessageBody("welfare", "福利 · 今日已签到 · 连续 5 天"), "今日已签到 · 连续 5 天");
});

test("keeps messages that do not repeat the slot label", () => {
  assert.equal(logMessageBody("vehicle", "采样 2026/12/23 · 电量 62%"), "采样 2026/12/23 · 电量 62%");
  assert.equal(logMessageBody("change", "翻到 17 页 · 本次 168 条"), "翻到 17 页 · 本次 168 条");
  assert.equal(logMessageBody("stock_watch", "车辆 · 开始拉取…"), "车辆 · 开始拉取…");
  assert.equal(logMessageBody("stock_watch", "库存 ·没有空格"), "库存 ·没有空格");
});

test("every slot label is stripped only with the separator", () => {
  for (const [slot, label] of Object.entries(SLOT_LABELS)) {
    assert.equal(logMessageBody(slot as keyof typeof SLOT_LABELS, `${label} · 完成`), "完成");
  }
});
