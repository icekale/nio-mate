import assert from "node:assert/strict";
import test from "node:test";
import { changePollLabel, normalizeVehiclePollEnv, parsePollSec, readingPace } from "./poll-schedule";

test("不记录行程时按填写的间隔，没有填写用默认的", () => {
  assert.equal(readingPace({ NIO_DRIVE_TRACKING: "0", NIO_VEHICLE_POLL_DAY_SEC: "1200" }), "行驶中每 15 分钟，白天每 20 分钟，夜间每 1 小时");
});

test("记录行程时，填得更短的才算数", () => {
  assert.equal(readingPace({ NIO_VEHICLE_POLL_DAY_SEC: "1200" }), "行驶中每 1 分钟，其他时间每 5 分钟");
  assert.equal(readingPace({ NIO_VEHICLE_POLL_DRIVING_SEC: "30" }), "行驶中每 30 秒，其他时间每 5 分钟");
});

test("填得不对时用默认的，最短 15 秒", () => {
  assert.deepEqual(["", "abc", "-5", "3", "61.7", undefined].map(text => parsePollSec(text, 900)), [900, 900, 900, 15, 61, 900]);
  assert.equal(normalizeVehiclePollEnv({ NIO_VEHICLE_POLL_DAY_SEC: " " }).NIO_VEHICLE_POLL_DAY_SEC, "1800");
  assert.deepEqual([86400, 7200, 300, 45, undefined].map(changePollLabel), ["每 1 天", "每 2 小时", "每 5 分钟", "每 45 秒", "—"]);
});
