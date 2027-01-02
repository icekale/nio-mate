import assert from "node:assert/strict";
import test from "node:test";
import { dailyPaths, fetchDayDrives } from "./daily-paths";
import { localDayKey } from "./date-utils";
import type { DriveRecord } from "./timeline";
import type { Track } from "./tracks";

const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime();
const drive = (day: number, hour: number, more: Partial<DriveRecord> = {}) =>
  ({ id: `${day}-${hour}`, startAt: at(day, hour), endAt: at(day, hour) + 6e5, distanceKm: 5, ...more }) as DriveRecord;
const track = (startAt: number): Track => ({ startAt, distanceKm: 5, points: [[31, 120], [31.1, 120.1]] });

/** 服务器上有的两种行程；`null` 是读取失败 */
async function read(recorded: DriveRecord[], earlier: DriveRecord[] | null) {
  const before = globalThis.fetch;
  globalThis.fetch = async input => {
    const drives = String(input).startsWith("/api/earlier-drives") ? earlier : recorded;
    return drives ? Response.json({ ok: true, drives }) : Response.json({ ok: false, error: "读不到" }, { status: 500 });
  };
  try { return await fetchDayDrives(); } finally { globalThis.fetch = before; }
}

test("装好应用那天没有记录到、从车企读来的行程也列在当天", async () => {
  const found = dailyPaths(await read([drive(31, 9)], [drive(30, 20, { fromNio: true }), drive(30, 8, { fromNio: true })]), [track(at(30, 8)), track(at(31, 9))]);
  assert.deepEqual(found.map(path => [path.day, path.distanceKm]), [[localDayKey(at(31, 9)), 5], [localDayKey(at(30, 8)), 10]]);
  // 从早到晚连续编号；没有路线的那段也在
  assert.deepEqual(found[1].trips.map(trip => [trip.index, trip.drive.id, trip.points.length]), [[1, "30-8", 2], [2, "30-20", 0]]);
});

test("合并过的行程按每一段列出", async () => {
  const legs = [8, 11].map(hour => ({ startAt: at(30, hour), endAt: at(30, hour) + 6e5, distanceKm: 3 })) as DriveRecord["legs"];
  const [path] = dailyPaths(await read([], [drive(30, 8, { fromNio: true, legs })]), [track(at(30, 8)), track(at(30, 11))]);
  assert.deepEqual(path.trips.map(trip => [trip.index, trip.drive.distanceKm, trip.points.length]), [[1, 3, 2], [2, 3, 2]]);
});

test("从车企读来的行程读取失败时报错，不当作那几天没开过车", async () => {
  await assert.rejects(read([drive(31, 9)], null), /读不到/);
});

test("只列最近几个有行程的日子，最早的一天也是完整的", () => {
  const drives = [1, 3, 4, 9].flatMap(day => [drive(day, 8), drive(day, 18)]);
  assert.deepEqual(dailyPaths(drives, [], 3).map(path => [path.day.slice(-2), path.trips.length]), [["09", 2], ["04", 2], ["03", 2]]);
});
