import assert from "node:assert/strict";
import test from "node:test";
import { carFacts, stateLine } from "../../apps/web/car-status.js";
import { detailGroups, type DetailsInput } from "./details";
import type { VehicleResponse } from "./vehicle";

type Blocks = Record<string, Record<string, unknown>>;

const PARKED: Blocks = {
  exterior_status: { vehicle_state: 2, mileage: 10289 },
  soc_status: { soc: 50, remaining_range: 300, charge_state: 0, max_soc: 100, sample_time: 1 },
  door_status: { vehicle_lock_status: 1, door_ajar_front_left_status: 1, door_ajar_front_right_status: 1, door_ajar_rear_left_status: 1,
    door_ajar_rear_right_status: 1, engine_hood_ajar_status: 1, tailgate_ajar_status: 1, second_charge_port_ajar_status: 1 },
  window_status: { win_front_left_posn: 0, win_front_right_posn: 0, win_rear_left_posn: 0, win_rear_right_posn: 0, sun_roof_posn: 0, mirr_frnt_le_sts: 1, mirr_frnt_ri_sts: 1 },
  tyre_status: { front_left_wheel_press_bar: 2.4, front_right_wheel_press_bar: 2.5, rear_left_wheel_press_bar: 2.4, rear_right_wheel_press_bar: 2.4 },
  hvac_status: { temperature: 11.665751, outside_temperature: 9.3, air_conditioner_on: false },
};
const car = (changes: Blocks = {}, alarm?: unknown[]) => ({
  data: { alarm, status: Object.fromEntries([...new Set([...Object.keys(PARKED), ...Object.keys(changes)])].map(key => [key, { ...PARKED[key], ...changes[key] }])) },
}) as unknown as VehicleResponse;
const only = (status: Blocks) => ({ data: { status } }) as unknown as VehicleResponse;
const facts = (data: VehicleResponse) => carFacts(data).map(({ label, value, warn }) => `${label} ${value}${warn ? " !" : ""}`);
const rows = (id: string, input: DetailsInput) => detailGroups(input).find(group => group.id === id)?.rows.map(({ label, value, warn }) => `${label} ${value}${warn ? " !" : ""}`);

test("停着的车写明锁、门窗、胎压、温度和报警，温度最多一位小数", () => {
  assert.deepEqual(facts(car({}, [])), ["车锁 已上锁", "门窗 全部关闭", "胎压 2.4–2.5 bar，四轮正常", "车内 / 车外 11.7° / 9.3°", "报警 没有", "总里程 10,289 km"]);
});

test("没锁、没关、胎压不对要留意；开着车时开窗和没锁很平常", () => {
  const open = { door_status: { vehicle_lock_status: 0 }, window_status: { win_front_left_posn: 30, sun_roof_posn: 35 }, tyre_status: { front_right_wheel_press_bar: 2.1 } };
  assert.deepEqual(facts(car(open)).slice(0, 3), ["车锁 没锁 !", "门窗 左前窗、天窗没关 !", "胎压 右前 2.1 bar 偏低 !"]);
  const driving = car({ ...open, exterior_status: { vehicle_state: 1 } });
  assert.deepEqual(facts(driving).slice(0, 3), ["车锁 没锁", "门窗 左前窗、天窗开着", "胎压 右前 2.1 bar 偏低 !"]);
  assert.deepEqual(rows("body", { data: driving })?.slice(0, 2), ["车门 都关着", "车窗 左前窗 30%、天窗 35%"]);
  assert.equal(facts(car({ tyre_status: { rear_left_wheel_temp: 82 } }))[2], "胎压 左后胎温 82°C 偏高 !");
  assert.equal(facts(car({ tyre_status: { rear_left_wheel_temp: 82, rear_left_wheel_press_bar: 3.5 } }))[2], "胎压 左后 3.5 bar 偏高、左后胎温 82°C 偏高 !");
});

test("车没有上报的写“—”，不当作正常；整张都没有的卡片不列", () => {
  const bare = only({ soc_status: { soc: 62 } });
  assert.deepEqual(facts(bare), ["车锁 —", "门窗 —", "胎压 —", "车内 / 车外 —", "报警 —", "总里程 —"]);
  assert.deepEqual(detailGroups({ data: bare }).map(group => group.id), ["battery", "cabin"]);
  const { vehicle_lock_status: _, ...doors } = PARKED.door_status;
  assert.equal(facts(only({ door_status: doors }))[1], "门窗 车门都关着");
  assert.equal(facts(only({ window_status: PARKED.window_status }))[1], "门窗 车窗都关着");
});

test("只上报了一部分门窗时不写全部关闭", () => {
  const without = (block: string, key: string) => { const data = car(); delete (data.data.status as unknown as Blocks)[block][key]; return data; };
  const some = "已上报的都关着";
  assert.equal(facts(only({ door_status: { door_ajar_front_left_status: 1 }, window_status: { win_front_left_posn: 0 } }))[1], "门窗 " + some);
  assert.equal(facts(only({ door_status: { door_ajar_front_left_status: 1 } }))[1], "门窗 " + some);
  assert.equal(facts(without("door_status", "door_ajar_rear_right_status"))[1], "门窗 " + some);
  assert.equal(facts(without("door_status", "tailgate_ajar_status"))[1], "门窗 " + some);
  // 大于 100 是车不知道，和没有上报一样
  const unread = car({ window_status: { win_rear_right_posn: 101 } });
  assert.equal(facts(unread)[1], "门窗 " + some);
  assert.deepEqual(rows("body", { data: unread })?.slice(0, 3), ["车门 都关着", "车窗 " + some, "前舱盖和尾门 都关着"]);
  assert.equal(rows("body", { data: without("door_status", "door_ajar_rear_right_status") })?.[0], "车门 " + some);
  assert.equal(rows("body", { data: without("door_status", "tailgate_ajar_status") })?.[2], "前舱盖和尾门 " + some);
  const blind = { win_front_left_posn: 101, win_front_right_posn: 101, win_rear_left_posn: 101, win_rear_right_posn: 101, sun_roof_posn: 101 };
  assert.equal(facts(car({ window_status: blind }))[1], "门窗 车门都关着");
  assert.deepEqual(rows("body", { data: car({ window_status: blind }) })?.slice(0, 2), ["车门 都关着", "前舱盖和尾门 都关着"]);
  // 没关的照样写出来
  assert.equal(facts(car({ window_status: { win_rear_right_posn: 101, win_front_left_posn: 30 } }))[1], "门窗 左前窗没关 !");
});

test("天窗没有读数时只说车窗，不影响全部关闭", () => {
  for (const sun_roof_posn of [101, undefined]) {
    const data = car({ window_status: { sun_roof_posn } });
    assert.equal(facts(data)[1], "门窗 全部关闭");
    assert.equal(rows("body", { data })?.[1], "车窗 都关着");
  }
});

test("车在做什么只写一遍，行驶和换电时不写未充电", () => {
  const now = (vehicle_state: number, charge_state: number, fota_status = 0) => stateLine(car({ exterior_status: { vehicle_state }, soc_status: { charge_state }, fota_status: { fota_status } }));
  assert.equal(now(2, 0), "已驻车 · 未充电");
  assert.equal(now(3, 1), "充电中");
  assert.equal(now(1, 0), "行驶中");
  assert.equal(now(4, 0), "换电中");
  assert.equal(now(4, 0, 4), "升级中");
});

test("正在下载的新版本不算当前版本", () => {
  const fota_status = { current_version: "ES9.G1_a*2.1.0", last_version: "ES9.G1_b*2.0.0", fota_status: 7, download_percent: 42.4 };
  assert.deepEqual(rows("software", { data: car({ fota_status }) }), ["新版本 2.1.0 正在下载 42%", "当前版本 2.0.0"]);
  assert.deepEqual(rows("software", { data: car({ fota_status: { ...fota_status, fota_status: 0 } }) }), ["当前版本 2.1.0", "上一版本 2.0.0"]);
});

test("充电时先写功率；有货的商品才列库存提醒", () => {
  const charging = car({ exterior_status: { vehicle_state: 3 }, soc_status: { charge_state: 1, charging_power: 6980 } });
  assert.deepEqual(rows("battery", { data: charging }), ["充电功率 7 kW", "预计充满 —", "CLTC / 实估续航 300 / — km", "满电续航 600 km · 100 度电池", "充电上限 100%"]);
  const item = (name: string, status: string) => ({ id: name, name, status, url: "https://example.invalid/" + name });
  const stock = { items: [item("换电券", "out_of_stock"), item("驾享券", "in_stock")], pollSec: 900 } as unknown as DetailsInput["stock"];
  assert.deepEqual(detailGroups({ data: car(), stock }).at(-1), { id: "stock", title: "库存提醒", rows: [{ label: "驾享券", value: "有货，打开商品页", href: "https://example.invalid/驾享券" }] });
  assert.equal(rows("stock", { data: car(), stock: { items: [item("换电券", "out_of_stock")], pollSec: 900 } as unknown as DetailsInput["stock"] }), undefined);
});
