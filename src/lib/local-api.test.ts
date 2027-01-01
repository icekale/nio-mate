import assert from "node:assert/strict";
import test from "node:test";
import { localFetch, lookAtCompanion, showCar } from "./local-api";
import { fetchVehicleData } from "./storage";
import { photoUrl } from "./vehicle-photos";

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
