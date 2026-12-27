import assert from "node:assert/strict";
import test from "node:test";
import { isCardEmpty } from "./card-rvs-data";
import type { VehicleResponse } from "./vehicle";

test("只收起没有数据的卡片，读取出错的仍然显示", () => {
  const car = {
    data: { status: { special_status: {}, box_status: { sample_time: 1 }, frdg_status: { fridge_on_off_sts: 0 } } },
  } as unknown as VehicleResponse;
  const failed = { journey: { ok: false, at: 1, error: "读取失败" } };
  const ids = ["tyre", "special", "box", "recent_journey", "home_charger", "frdg", "connection", "stock_swap"];
  assert.deepEqual(ids.filter((id) => isCardEmpty(car, id)), ["tyre", "special", "box", "recent_journey", "home_charger"]);
  assert.equal(isCardEmpty(car, "recent_journey", failed), false);
});
