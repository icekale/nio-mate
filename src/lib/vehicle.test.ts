import assert from "node:assert/strict";
import test from "node:test";
import { batteryPackLabel } from "./vehicle";

test("乐道按车型区分 60 度和 85 度电池，蔚来保持 75/100 度", () => {
  assert.equal(batteryPackLabel(540, "onvo", "L60"), "（60 度电池）");
  assert.equal(batteryPackLabel(690, "onvo", "L60"), "（85 度电池）");
  assert.equal(batteryPackLabel(605, "onvo", "L90"), "（85 度电池）");
  assert.equal(batteryPackLabel(500, "nio"), "（75 度电池）");
  assert.equal(batteryPackLabel(600, "nio"), "（100 度电池）");
});
