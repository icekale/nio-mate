import assert from "node:assert/strict";
import test from "node:test";
import { autoRows, chargeLimit } from "./vehicle-display";

test("充电上限不显示没有打开的锁定值", () => {
  assert.equal(chargeLimit({ max_soc: 100, lock_soc: 90, soc_lock_status: 0 }), 100);
  assert.equal(chargeLimit({ max_soc: 100, lock_soc: 90, soc_lock_status: 1 }), 90);
  assert.equal(chargeLimit({ max_soc: 100, charging_limit: 80, lock_soc: 0, soc_lock_status: 0 }), 80);
  assert.equal(chargeLimit(undefined), null);
});

test("电瓶和冰箱卡片显示中文，没有中文名的字段照原样列出", () => {
  const rows = autoRows({
    lv_batt_soc_fr: 90, power_outlet_sts: 0, fridge_door_sts: 2, fridge_mod_sts: 0, fridge_on_off_sts: 1, fridge_set_temp: 4,
    new_field: 3, sample_time: 1,
  });
  assert.deepEqual(rows.map(({ label, value }) => `${label} ${value}`), [
    "前电瓶电量 90%", "车内电源插座 关闭", "冰箱门 关闭", "冰箱模式 冷藏", "冰箱开关 开启", "设定温度 4°C", "new_field 3",
  ]);
});
