import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import test from "node:test";
import { carPlan, modelCode } from "./car-plan";

test("车况图按车型的真实比例绘制，认不出车型时按 ES6", () => {
  const [es9, wagon] = [carPlan("ES9"), carPlan("ET5T")];
  assert.ok(Math.abs(es9.length / wagon.length - 5365 / 4790) < 1e-9);
  assert.ok(Math.abs((es9.rear - es9.front) / es9.length - 3250 / 5365) < 1e-9);
  // 旅行版的车顶比轿车长
  assert.ok(wagon.cabin(457.5) > carPlan("ET5").cabin(457.5) + 30);
  assert.equal(carPlan(modelCode({ name: "我的车" })).length, carPlan("ES6").length);
  assert.equal(modelCode({ name: "我的 ET5 Touring" }), "ET5T");
});

test("乐道和萤火虫的车按自己的比例绘制，并有备用车型图", () => {
  for (const [name, length] of [["乐道 L60", 4828], ["L80", 5145], ["L90 六座版Pro", 5145], ["firefly萤火虫 夜行生物", 4003]] as const) {
    const code = modelCode({ name })!;
    assert.ok(Math.abs(carPlan(code).length / carPlan("ES6").length - length / 4854) < 1e-9, name);
    for (const size of ["", "-small"]) assert.ok(existsSync(new URL(`../../apps/web/cars/${code}${size}.webp`, import.meta.url)), code + size);
  }
  // 车主起的名字里有别的车型时，以车型为准
  assert.equal(modelCode({ model: "ES6", name: "L90 的弟弟" }), "ES6");
  assert.equal(modelCode({ name: "ES6 萤火虫" }), "ES6");
});
