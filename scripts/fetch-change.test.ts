import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import { setDesktopSession } from "./nio-session.js";
import { runChangeOnce } from "./fetch-change.js";
import { getChangeFile, getChangeLedgerStateFile } from "./paths.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-change-"));

beforeEach(() => {
  process.env.NIO_APP_MODE = "electron";
  process.env.NIO_DATA_DIR = fs.mkdtempSync(path.join(dir, "data-"));
  process.env.NIO_CHANGE_API_MODE = "cursor";
  process.env.NIO_CHANGE_ACCESS_TOKEN = "test-token";
  delete process.env.NIO_CHANGE_API_URL;
  setDesktopSession(null);
});

after(() => fs.rmSync(dir, { recursive: true, force: true }));

const order = (orderNo: string, createTime: number) => ({
  orderNo, createTime, orderStatus: 1, orderStatusName: "完成",
});

function page(orders: unknown[], hasMore: boolean, cursorId?: string) {
  return Response.json({
    resultCode: "0000",
    resultData: {
      data: orders,
      hasMore,
      ...(cursorId ? { lastCursorCreateTime: "2026-12-22 10:00:00", lastCursorId: cursorId } : {}),
    },
  });
}

test("cursor sync runs full history once, then stops at the first unchanged page", async t => {
  const calls: string[] = [];
  let incremental = false;
  t.mock.method(globalThis, "fetch", async (input: string | URL) => {
    const url = new URL(String(input));
    const cursor = url.searchParams.get("lastCursorId");
    calls.push(cursor ?? "first");
    if (!incremental) {
      return cursor ? page([order("B", 2)], false) : page([order("A", 3)], true, "c1");
    }
    return page([order("A", 3), order("B", 2)], true, "c2");
  });

  await runChangeOnce();
  assert.deepEqual(calls, ["first", "c1"]);
  const first = JSON.parse(fs.readFileSync(getChangeFile(), "utf8"));
  assert.equal(first.resultData.data.length, 2);
  assert.equal(JSON.parse(fs.readFileSync(getChangeLedgerStateFile(), "utf8")).backfillComplete, true);

  incremental = true;
  calls.length = 0;
  await runChangeOnce();
  assert.deepEqual(calls, ["first"]);
});

test("hasMore without a next cursor does not mark history backfill complete", async t => {
  t.mock.method(globalThis, "fetch", async () => page([order("A", 3)], true));
  await runChangeOnce();
  const state = JSON.parse(fs.readFileSync(getChangeLedgerStateFile(), "utf8"));
  assert.equal(state.backfillComplete, false);
});
