import assert from "node:assert/strict";
import test from "node:test";

const sent: unknown[] = [];
let stored: unknown = {};
Object.assign(globalThis, {
  window: Object.assign(new EventTarget(), { nioAccount: {} }), location: { pathname: "/", search: "" },
  fetch: async (_: string, init?: RequestInit) => { if (init?.method === "PUT") sent.push(JSON.parse(String(init.body))); return Response.json(stored); },
});
const { hydrateCardLayout, loadCardLayout, ORDER_CARDS, resetCardLayout, saveCardLayout, toggleCardVisibility, VEHICLE_CARDS } = await import("./card-layout");
const ids = VEHICLE_CARDS.map(card => card.id);

test("以前存的排列：去掉没有了的，分成两张的换成两张，新卡片放在相关的后面", async () => {
  stored = { vehicle: { order: ["light", "stock_watch", "battery", "doors_toggle", "charging", "light"], hidden: ["stock_watch", "order_table"] } };
  await hydrateCardLayout();
  const { order, hidden } = loadCardLayout("vehicle", VEHICLE_CARDS);
  assert.deepEqual(order.slice(0, 8), ["light", "stock_swap", "stock_drive", "battery", "daily_mileage", "recent_journey", "charging", "home_charger"]);
  assert.deepEqual([...order].sort(), [...ids].sort());
  assert.deepEqual(hidden, ["stock_swap", "stock_drive"]);
});

test("没有排过时按默认的顺序；收起一张后两组一起存", async () => {
  stored = {};
  await hydrateCardLayout();
  const layout = loadCardLayout("vehicle", VEHICLE_CARDS);
  assert.deepEqual(layout, { order: ids, hidden: [] });
  saveCardLayout("vehicle", toggleCardVisibility(layout, "light"), VEHICLE_CARDS);
  assert.deepEqual(sent.at(-1), { vehicle: { order: ids, hidden: ["light"] }, orders: { order: ORDER_CARDS.map(card => card.id), hidden: [] } });
  assert.deepEqual(toggleCardVisibility(loadCardLayout("vehicle", VEHICLE_CARDS), "light").hidden, []);
  assert.deepEqual(resetCardLayout("vehicle"), { order: ids, hidden: [] });
});

test("最后一张不能收起", () => {
  const one = { order: ["a", "b"], hidden: ["a"] };
  assert.equal(toggleCardVisibility(one, "b"), one);
});
