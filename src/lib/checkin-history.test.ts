import assert from "node:assert/strict";
import test from "node:test";
import { checkinDays } from "./checkin-history";

test("连续签到天数补上没有记录的日期，漏签的日期保留", () => {
  const entry = (day: string, checkedIn: boolean, continuousDays: number) => ({ day, checkedIn, continuousDays, source: "", at: 0 });
  const days = checkinDays([entry("2026-12-18", false, 0), entry("2026-12-24", true, 6), entry("2026-12-27", true, 9)]);
  const checked = [...days].filter(([, done]) => done).map(([day]) => day).sort();
  assert.equal(checked.length, 9);
  assert.deepEqual([checked[0], checked[8]], ["2026-12-19", "2026-12-27"]);
  assert.equal(days.get("2026-12-18"), false);
  assert.equal(days.has("2026-12-17"), false, "没有记录的日期不算漏签");
});
