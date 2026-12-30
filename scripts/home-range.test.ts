import assert from "node:assert/strict";
import test from "node:test";
import { rangeView } from "../apps/web/garage.js";

test("首页续航在 CLTC 和实估之间切换，另一个放在下面；只有一个读数时就显示那个", () => {
  const reading = { range: 238, actualRange: 163 };
  assert.deepEqual(rangeView(reading), { shown: ["CLTC 续航", 238], other: ["实估续航", 163] });
  assert.deepEqual(rangeView(reading, true), { shown: ["实估续航", 163], other: ["CLTC 续航", 238] });
  assert.deepEqual(rangeView({ range: null, actualRange: 163 }), { shown: ["实估续航", 163], other: undefined });
});
