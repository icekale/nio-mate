import assert from "node:assert/strict";
import test from "node:test";
import { autoRows, chargeLimit, degrees, softwareState, tyreReadings } from "./vehicle-display";

test("充电上限不显示没有打开的锁定值", () => {
  assert.equal(chargeLimit({ max_soc: 100, lock_soc: 90, soc_lock_status: 0 }), 100);
  assert.equal(chargeLimit({ max_soc: 100, lock_soc: 90, soc_lock_status: 1 }), 90);
  assert.equal(chargeLimit({ max_soc: 100, charging_limit: 80, lock_soc: 0, soc_lock_status: 0 }), 80);
  assert.equal(chargeLimit(undefined), null);
});

test("装好之前车上还是原来的版本，写明新版本走到哪一步", () => {
  const fota = { current_version: "ET7.G1.F.AO.01_l5ya6u*4.0.0", last_version: "ET7.G1.F.AO.01_x*3.5.0", download_percent: 0, flash_progress: 0 };
  const coming = (step: number, more = {}) => softwareState({ ...fota, fota_status: step, ...more });
  assert.deepEqual(coming(7, { download_percent: 42.4 }), { running: "3.5.0", before: "", coming: { version: "4.0.0", step: "正在下载 42%", percent: 42 } });
  assert.deepEqual(coming(4, { flash_progress: 640 }).coming, { version: "4.0.0", step: "正在安装 64%", percent: 64 });
  assert.deepEqual([6, 3].map(step => coming(step).coming?.step), ["准备下载", "等待安装"]);
  // 没有进度时不写成 0%
  assert.deepEqual(coming(7, { download_percent: null }).coming, { version: "4.0.0", step: "正在下载", percent: null });
  assert.deepEqual(coming(0), { running: "4.0.0", before: "3.5.0", coming: null });
  assert.deepEqual(softwareState({ current_version: "v2.1.5", last_version: "2.1.5", fota_status: 7 }), { running: "2.1.5", before: "", coming: null });
  assert.deepEqual(softwareState(undefined), { running: "", before: "", coming: null });
});

test("胎压和胎温超出范围要留意，没有读数的不当作 0", () => {
  const tyres = tyreReadings({ front_left_wheel_press_bar: 2.1, front_left_wheel_temp: 8, front_right_wheel_press_bar: 3.5, rear_left_wheel_press_bar: 2.5, rear_left_wheel_temp: 76, rear_right_wheel_press_bar: 0, rear_right_wheel_temp: 0 });
  assert.deepEqual(tyres.map(({ label, press, warn, low, high, hot }) => [label, press, warn, low && "low", high && "high", hot && "hot"].filter(value => value !== false)), [["左前", 2.1, true, "low"], ["右前", 3.5, true, "high"], ["左后", 2.5, true, "hot"], ["右后", null]]);
  assert.deepEqual([degrees(11.665751), degrees(9, "°C"), degrees(null)], ["11.7°", "9°C", "—"]);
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
