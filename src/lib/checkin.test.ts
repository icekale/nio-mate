import assert from "node:assert/strict";
import test from "node:test";
import { extractCheckinFields, normalizeCheckinData } from "./checkin";

test("签到状态放在哪一层都能找到，先找到的算数", () => {
  assert.deepEqual(extractCheckinFields({ data: { list: [1], info: { checked_in: "1", continuous_days: "12" } } }), { checked_in: true, continuous_days: 12 });
  assert.deepEqual(extractCheckinFields({ data: { checked_in: { checked: false, days: 3 }, other: { checked_in: true, days: 9 } } }), { checked_in: false, continuous_days: 3 });
  assert.equal(extractCheckinFields({ data: { days: 3 } }), null);
});

test("内容不对的当作没有", () => {
  assert.deepEqual(normalizeCheckinData({ checked_in: true, run_day: "2027-01-03", request_id: 5 }), { checked_in: true, continuous_days: 0, run_day: "2027-01-03", server_time: undefined, request_id: null });
  for (const raw of [null, "x", [], { checked_in: "也许" }]) assert.equal(normalizeCheckinData(raw), null);
});
