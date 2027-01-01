import assert from "node:assert/strict";
import test from "node:test";
import { companionLabel, fullName, shownCompanions } from "../apps/web/garage.js";

test("老伙伴平时不占切换栏，正在看的那位才出现；账号下没有车时都列出来", () => {
  const [es8, et5] = [{ key: "es8" }, { key: "et5" }];
  assert.deepEqual(shownCompanions([{ key: "es9" }], [es8, et5], "es9"), []);
  assert.deepEqual(shownCompanions([{ key: "es9" }], [es8, et5], "es8"), [es8]);
  assert.deepEqual(shownCompanions([], [es8, et5]), [es8, et5]);
});

test("手机上的车名写全名，只有重名的同款车才编号；没起名的老伙伴照样有名字", () => {
  const cars = [{ name: "我的ES9", model: "ES9" }, { name: "我的爱车", model: "ET5" }, { name: "我的爱车", model: "ET5" }];
  assert.deepEqual(cars.map(car => fullName(car, cars)), ["我的 ES9", "我的爱车 · 1", "我的爱车 · 2"]);
  const former = [{ name: null, model: "ES8" }];
  assert.equal(companionLabel(former[0], former, fullName), "老伙伴");
});
