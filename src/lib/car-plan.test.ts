import assert from "node:assert/strict";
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
