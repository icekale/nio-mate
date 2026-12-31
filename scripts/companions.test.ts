import assert from "node:assert/strict";
import test from "node:test";
import { shownCompanions } from "../apps/web/garage.js";

test("老伙伴平时不占切换栏，正在看的那位才出现；账号下没有车时都列出来", () => {
  const [es8, et5] = [{ key: "es8" }, { key: "et5" }];
  assert.deepEqual(shownCompanions([{ key: "es9" }], [es8, et5], "es9"), []);
  assert.deepEqual(shownCompanions([{ key: "es9" }], [es8, et5], "es8"), [es8]);
  assert.deepEqual(shownCompanions([], [es8, et5]), [es8, et5]);
});
