import assert from "node:assert/strict";
import test from "node:test";
import type { EnvConfigResponse } from "./env-config";
import type { FetchLogSnapshot } from "./fetch-log";
import { intervalsMatter, readingPace, toMinutes, toSeconds } from "./poll-schedule";
import { isPart, readBriefs, settingsParts } from "./settings-page";
import { nearTime } from "./vehicle";

const polls = { NIO_VEHICLE_POLL_DRIVING_SEC: "900", NIO_VEHICLE_POLL_DAY_SEC: "1800", NIO_VEHICLE_POLL_NIGHT_SEC: "3600" };

test("写的是实际多久读一次：记录行程时不写 900、1800、3600 秒", () => {
  const tracking = { ...polls, NIO_DRIVE_TRACKING: "1" };
  assert.equal(readingPace(tracking), "行驶中每 1 分钟，其他时间每 5 分钟");
  assert.equal(intervalsMatter(tracking), false, "填了也没有用，不显示输入框");
  assert.equal(readingPace({ ...polls, NIO_DRIVE_TRACKING: "0" }), "行驶中每 15 分钟，白天每 30 分钟，夜间每 1 小时");
  assert.equal(intervalsMatter({ ...polls, NIO_DRIVE_TRACKING: "0" }), true);
  // 以前填过更短的，现在仍按它读，要能看到和改掉
  const shorter = { ...tracking, NIO_VEHICLE_POLL_DAY_SEC: "120" };
  assert.equal(readingPace(shorter), "行驶中每 1 分钟，白天每 2 分钟，夜间每 5 分钟");
  assert.equal(intervalsMatter(shorter), true);
});

test("间隔按分钟填，存成秒；填得不对时不保存", () => {
  assert.deepEqual(["900", "90", "15", "100"].map(toMinutes), ["15", "1.5", "0.25", "1.67"]);
  assert.deepEqual(["15", "1.5", "0.25"].map(toSeconds), ["900", "90", "15"]);
  for (const wrong of ["", " ", "0", "-1", "0.1", "abc"]) assert.equal(toSeconds(wrong), null, wrong);
});

test("菜单：Mac 应用多一项菜单栏，家庭成员里的管理员没有 AI 查询", () => {
  assert.deepEqual(settingsParts({ mac: false, family: false }).flat(), ["reading", "alerts", "backup", "look", "home", "ai", "log", "more"]);
  assert.ok(settingsParts({ mac: true, family: false }).flat().includes("tray"));
  assert.equal(settingsParts({ mac: false, family: true }).flat().includes("ai"), false);
  assert.ok(isPart("alerts"));
  for (const wrong of ["", null, "vehicle", "toString"]) assert.equal(isPart(wrong), false, String(wrong));
});

test("前后一天写今天、昨天和明天，跨年也对", () => {
  const now = new Date(2027, 0, 1, 0, 30).getTime(), at = (day: number, hour: number) => new Date(2027, 0, day, hour, 5).getTime();
  assert.equal(nearTime(at(1, 9), now), "今天 09:05");
  assert.equal(nearTime(at(0, 23), now), "昨天 23:05");
  assert.equal(nearTime(at(2, 0), now), "明天 00:05");
  assert.match(nearTime(at(3, 8), now), /^01\/03/);
});

test("手机列表写每一项的现状；家庭成员不去问只有主人能看的，读不到的不写", async () => {
  const asked: string[] = [], real = globalThis.fetch;
  globalThis.fetch = (async (path: string) => {
    asked.push(path);
    if (path === "/api/auto-backup") return Response.json({ backup: { folder: { on: false, doneAt: 9, error: "旧的" }, webdav: { on: true, doneAt: Date.now(), error: "" } } });
    if (path === "/api/reader") return Response.json({ reader: { on: true } });
    return Response.json({ error: "读不到" }, { status: 500 });
  }) as typeof fetch;
  const env = { alerts: { NIO_ALERT_OFF: "tyre, streak" }, mqtt: { NIO_MQTT_ENABLED: "0" } } as EnvConfigResponse;
  const log = { logs: [
    { slot: "vehicle", level: "success" }, { slot: "vehicle", level: "error" }, { slot: "stock_watch", level: "error" }, { slot: "stock_watch", level: "error" },
  ] } as FetchLogSnapshot;
  const owner = { family: false, signedIn: true, stopped: false, cars: 2 }, kinds = ["tyre", "streak", "backup"];
  try {
    const mine = await readBriefs(owner, env, log, kinds);
    assert.equal(mine.reading?.text, "2 辆车");
    assert.equal(mine.alerts?.text, "1 项开着");
    assert.match(mine.backup!.text, /^今天 \d\d:\d\d 成功$/, "没开的位置以前失败过，不算");
    assert.deepEqual([mine.ai?.text, mine.home?.text], ["已开启", "没有接入"]);
    assert.deepEqual(mine.log, { text: "1 项失败", bad: true }, "只看每种任务最近的一次");
    asked.length = 0;
    const family = await readBriefs({ ...owner, family: true, stopped: true }, env, null, kinds);
    assert.deepEqual(asked, []);
    assert.deepEqual([family.backup, family.ai, family.reading?.bad], [undefined, undefined, true]);
  } finally { globalThis.fetch = real; }
});
