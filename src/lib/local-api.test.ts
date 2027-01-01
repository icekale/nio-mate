import assert from "node:assert/strict";
import test from "node:test";
import { localFetch, lookAtCompanion, showCar, fetchBrand } from "./local-api";
import { fetchVehicleData } from "./storage";

test("菜单栏换车后，页面上的内容仍写明是原来那辆车的", async t => {
  const asked: Array<string | null> = [];
  t.mock.method(globalThis, "fetch", async (_: string, init?: RequestInit) => {
    asked.push(new Headers(init?.headers).get("X-Vehicle"));
    return new Response("{}", { status: 404 });
  });
  await localFetch("/api/journeys");
  showCar("es9");
  await localFetch("/api/journeys", { method: "PUT" });
  // 换车时先读新的那辆，页面还没有换
  await fetchVehicleData("et5t");
  lookAtCompanion("es8");
  await localFetch("/api/journeys");
  lookAtCompanion("");
  await localFetch("/api/journeys");
  assert.deepEqual(asked, [null, "es9", "et5t", "es8", "es9"]);
  showCar("");
});

test("海报和页面按正在看的那辆车写品牌，不按当前登录的账号", async () => {
  const before = globalThis.fetch;
  globalThis.fetch = async () => Response.json({ session: { brand: "nio", vehicles: [{ key: "a", brand: "nio" }], companions: [{ key: "b", brand: "firefly" }, { key: "c" }] } });
  try {
    const seen = async (key: string) => { showCar(key); return fetchBrand(); };
    assert.deepEqual([await seen("a"), await seen("b"), await seen("c"), await seen("")], ["nio", "firefly", "nio", "nio"]);
  } finally { showCar(""); globalThis.fetch = before; }
});
