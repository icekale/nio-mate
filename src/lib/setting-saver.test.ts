import assert from "node:assert/strict";
import test from "node:test";
import { settingSaver } from "./setting-saver";

test("签到页的开关点一下就保存，没存上时变回原来的样子，连点以最后一次为准", async () => {
  const file: Record<string, string> = { NIO_CHECKIN_AUTO: "0", NIO_ACTIVITY_IDS: "1" };
  let offline = false;
  const checkin = settingSaver<string>(async change => {
    // 先点的反而更慢
    await new Promise(done => setTimeout(done, change.NIO_CHECKIN_AUTO === "1" ? 20 : 0));
    if (offline) throw new Error("连接不上");
    Object.assign(file, change);
  });
  checkin.loaded(file);

  assert.deepEqual(await checkin.keep("NIO_RADIO_CHECKIN_AUTO", "1"), { value: "1", error: undefined });
  assert.deepEqual(file, { NIO_CHECKIN_AUTO: "0", NIO_ACTIVITY_IDS: "1", NIO_RADIO_CHECKIN_AUTO: "1" });

  const [first, last] = await Promise.all([checkin.keep("NIO_CHECKIN_AUTO", "1"), checkin.keep("NIO_CHECKIN_AUTO", "0")]);
  assert.equal(first, null);
  assert.equal(last?.value, "0");
  assert.equal(file.NIO_CHECKIN_AUTO, "0");

  offline = true;
  assert.deepEqual(await checkin.keep("NIO_RADIO_CHECKIN_AUTO", "0"), { value: "1", error: "连接不上" });
});
