import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { enqueueDesktopNotification } from "./desktop-notify.js";

test("desktop notification queue appends with increasing ids and no-ops without env", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-desktop-notify-"));
  const file = path.join(dir, "desktop-notifications.json");
  delete process.env.NIO_DESKTOP_NOTIFY_FILE;
  assert.equal(enqueueDesktopNotification("ignored", "body"), null);
  process.env.NIO_DESKTOP_NOTIFY_FILE = file;
  try {
    const first = enqueueDesktopNotification("我的ES9 有货", "现在有货了", "stock", 1000);
    const second = enqueueDesktopNotification("低电量", "电量 15%", "vehicle", 2000);
    assert.equal(first?.id, 1);
    assert.equal(second?.id, 2);
    const queue = JSON.parse(fs.readFileSync(file, "utf8")) as Array<{ id: number; title: string; tag: string }>;
    assert.deepEqual(queue.map((item) => [item.id, item.title, item.tag]), [
      [1, "我的ES9 有货", "stock"],
      [2, "低电量", "vehicle"],
    ]);
  } finally {
    delete process.env.NIO_DESKTOP_NOTIFY_FILE;
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
