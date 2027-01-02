import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { DashboardCards } from "../components/DashboardCards";
import type { VehicleResponse } from "./vehicle";

/** 每张卡片写的字，用 | 隔开 */
function cards(status: object, more: object = {}, look = "classic"): Record<string, string> {
  const data = { request_id: "", result_code: "success", server_time: 0, data: { status: { vehicle_id: "1234567890123", soc_status: { soc: 50, remaining_range: 300 }, ...status }, ...more } };
  const page = renderToStaticMarkup(createElement(DashboardCards, { data: data as unknown as VehicleResponse, look, address: null, checking: false, onCheckStock: () => {}, brand: "nio" } as never));
  const split = look === "adjust" ? /class="adjust-small[ "]/ : /class="sortable-card-item"/;
  const text = page.split(split).slice(1).map(part => part.replace(/<svg.*?<\/svg>/g, "").replace(/^[^>]*>/, "").replace(/<[^>]+>/g, "|").replace(/\|+/g, "|").replace(/^\||\|$/g, ""));
  return Object.fromEntries(text.map(card => [card.split("|")[0], card]));
}
const WINDOWS = { win_front_left_posn: 0, win_front_right_posn: 0, win_rear_left_posn: 0, win_rear_right_posn: 0 };

test("车窗只上报了一部分，或者车不知道开了多少时，不写全部关闭", () => {
  const glance = (window_status: object) => cards({ window_status }, {}, "adjust")["车窗"].split("|")[1];
  assert.equal(glance(WINDOWS), "全部关闭");
  assert.equal(glance({ ...WINDOWS, win_rear_left_posn: 101 }), "有的没有上报");
  assert.equal(glance({ win_front_left_posn: 0 }), "有的没有上报");
  assert.equal(glance({ ...WINDOWS, win_rear_left_posn: 30, sun_roof_posn: 101 }), "1 扇窗开着");
  // 大于 100 不是开度
  assert.match(cards({ window_status: { ...WINDOWS, win_rear_left_posn: 101 } })["车窗"], /左后窗\|—/);
});

test("温度卡片没有别的读数时，后面不再跟一句暂无数据", () => {
  const text = cards({ hvac_status: { temperature: 21, outside_temperature: 5, air_conditioner_on: false } })["温度 / 空调"];
  assert.match(text, /空调\|关闭/);
  assert.doesNotMatch(text, /暂无数据/);
});

test("有的门没有上报时只写锁没锁，都报了才写全部关闭", () => {
  const sides = ["front_left", "front_right", "rear_left", "rear_right"].map(side => `door_ajar_${side}_status`);
  const all = Object.fromEntries([...sides, "engine_hood_ajar_status", "tailgate_ajar_status", "second_charge_port_ajar_status"].map(key => [key, 1]));
  const glance = (door_status: object) => cards({ door_status }, {}, "adjust")["车门"].split("|")[1];
  assert.equal(glance({ ...all, vehicle_lock_status: 1 }), "全部关闭 · 已上锁");
  assert.equal(glance({ vehicle_lock_status: 1, door_ajar_front_left_status: 1 }), "已上锁");
  assert.equal(glance({ ...all, tailgate_ajar_status: 0, vehicle_lock_status: 0 }), "1 处开启 · 未上锁");
});

test("没有数据的卡片收起来，并写明是哪几张", () => {
  const shown = cards({});
  assert.equal(shown["轮胎"], undefined);
  assert.match(renderToStaticMarkup(createElement(DashboardCards, { data: { data: { status: { soc_status: { soc: 50 } } } }, look: "new", address: null, checking: false, onCheckStock: () => {}, brand: "nio" } as never)), /张卡片没有数据，已收起：[^<]*轮胎/);
});
