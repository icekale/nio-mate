import assert from "node:assert/strict";
import test from "node:test";
import { localFetch, lookAtCompanion, showCar, fetchBrand } from "./local-api";
import { fetchVehicleData } from "./storage";
import { photoUrl, uploadVehiclePhoto } from "./vehicle-photos";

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
  assert.deepEqual(asked, [null, "es9", "et5t", "es8"]);
  lookAtCompanion("");
  assert.equal(photoUrl("side", 3), "/api/vehicle-photos/side?v=3&vehicle=es9");
  showCar("");
});

test("照片传到一半时换了车，另一辆车的页面不会显示这组照片", async t => {
  const told: unknown[] = [];
  const scope = globalThis as { window?: unknown };
  scope.window = { dispatchEvent: (event: CustomEvent) => told.push(event.detail) };
  const photos = { side: 3 };
  let onTheWay = () => {};
  t.mock.method(globalThis, "fetch", async () => { onTheWay(); return Response.json({ photos }); });
  const file = new File(["x"], "side.png");
  showCar("es9");
  await uploadVehiclePhoto("side", file);
  onTheWay = () => showCar("et5t");
  await uploadVehiclePhoto("side", file);
  assert.deepEqual(told, [photos]);
  showCar("");
  delete scope.window;
});

test("海报和页面按正在看的那辆车写品牌，不按当前登录的账号", async () => {
  const before = globalThis.fetch;
  globalThis.fetch = async () => Response.json({ session: { brand: "nio", vehicles: [{ key: "a", brand: "nio" }], companions: [{ key: "b", brand: "firefly" }, { key: "c" }] } });
  try {
    const seen = async (key: string) => { showCar(key); return fetchBrand(); };
    assert.deepEqual([await seen("a"), await seen("b"), await seen("c"), await seen("")], ["nio", "firefly", "nio", "nio"]);
  } finally { showCar(""); globalThis.fetch = before; }
});
