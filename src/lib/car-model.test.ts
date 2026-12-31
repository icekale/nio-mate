import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import test from "node:test";
import { modelCode } from "./car-model";

test("从车型或名称里认出车型，每种都有备用车型图", () => {
  assert.equal(modelCode({ name: "我的 ET5 Touring" }), "ET5T");
  assert.equal(modelCode({ name: "我的车" }), undefined);
  for (const name of ["ES9", "ET7", "ET5T", "EC6", "乐道 L60", "L80", "L90 六座版Pro", "firefly萤火虫 夜行生物"]) {
    const code = modelCode({ name })!;
    for (const size of ["", "-small"]) assert.ok(existsSync(new URL(`../../apps/web/cars/${code}${size}.webp`, import.meta.url)), code + size);
  }
  // 车主起的名字里有别的车型时，以车型为准
  assert.equal(modelCode({ model: "ES6", name: "L90 的弟弟" }), "ES6");
  assert.equal(modelCode({ name: "ES6 萤火虫" }), "ES6");
});
