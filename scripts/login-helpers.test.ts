import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import { getMysteryBoxBlackbox, lotteryPageUrl, tongdunLoaderScript } from "./mystery-box-blackbox.js";
import { parseWebLogin } from "./nio-session.js";

test("website cookies parse the same way as in the Rust service", () => {
  const vectors = JSON.parse(fs.readFileSync(new URL("../fixtures/session/vectors.json", import.meta.url), "utf8")) as {
    parseWebLogin: Array<{ name: string; value: string; cookieExpiry: number | null; expected: unknown }>;
  };
  assert.ok(vectors.parseWebLogin.length > 5);
  for (const item of vectors.parseWebLogin) {
    assert.deepEqual(parseWebLogin(item.value, item.cookieExpiry ?? undefined), item.expected, item.name);
  }
});

test("the fingerprint page matches the activity page", async () => {
  const script = tongdunLoaderScript(5000);
  assert.match(script, /partner: "nio"/);
  assert.match(script, /appName: "community-app-h5"/);
  const url = new URL(lotteryPageUrl("plan-1"));
  assert.equal(url.searchParams.get("drawing_task_id"), "plan-1");
  process.env.NIO_MYSTERY_BOX_BLACKBOX = "manual-box";
  assert.equal(await getMysteryBoxBlackbox({ planId: "plan-1" }), "manual-box");
});
