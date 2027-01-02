import assert from "node:assert/strict";
import test from "node:test";
import { changePollLabel, getVehiclePollInfo, normalizeVehiclePollEnv, parsePollSec } from "./poll-schedule";

const at = (hour: number, minute = 0) => new Date(2027, 0, 3, hour, minute);
const sec = (env: Parameters<typeof getVehiclePollInfo>[0], state: number | null, now: Date, fota?: number) => getVehiclePollInfo(env, state, now, { fota_status: fota }).intervalSec;

test("不记录行程时按填写的间隔，没有填写用默认的", () => {
  const off = { NIO_DRIVE_TRACKING: "0", NIO_VEHICLE_POLL_DAY_SEC: "1200" };
  assert.deepEqual([sec(off, 1, at(23)), sec(off, 2, at(9)), sec(off, 2, at(17)), sec(off, 2, at(17, 1)), sec(off, null, at(8, 59))], [900, 1200, 1200, 3600, 3600]);
});

test("记录行程时，填得更短的才算数；装新软件时最勤", () => {
  assert.deepEqual([sec({}, 1, at(12)), sec({}, 2, at(12)), sec({}, 2, at(2))], [60, 300, 300]);
  assert.equal(sec({ NIO_VEHICLE_POLL_DRIVING_SEC: "30" }, 1, at(12)), 30);
  assert.deepEqual([sec({}, 2, at(12), 4), sec({}, 2, at(12), 0)], [120, 300]);
});

test("填得不对时用默认的，最短 15 秒", () => {
  assert.deepEqual(["", "abc", "-5", "3", "61.7", undefined].map(text => parsePollSec(text, 900)), [900, 900, 900, 15, 61, 900]);
  assert.equal(normalizeVehiclePollEnv({ NIO_VEHICLE_POLL_DAY_SEC: " " }).NIO_VEHICLE_POLL_DAY_SEC, "1800");
  assert.deepEqual([86400, 7200, 300, 45, undefined].map(changePollLabel), ["每 1 天", "每 2 小时", "每 5 分钟", "每 45 秒", "—"]);
});
