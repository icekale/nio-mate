import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import { mapCoordsFromGcj02 } from "./gcj02";
import { MAP_TILES, mapPoint } from "./map-tiles";
import { mapsUrl } from "./vehicle";

test("maps load without a key and put the car where NIO reported it", () => {
  // The desktop app draws maps in its main page, the web version in module pages. Each has its own
  // security rules, and both must allow the tiles.
  const rules = fs.readFileSync(new URL("../../crates/nio-api/src/guards.rs", import.meta.url), "utf8");
  const host = new URL(MAP_TILES.url.replace("{s}", MAP_TILES.subdomains[0])).hostname;
  assert.ok(host.endsWith(".is.autonavi.com"));
  for (const page of ["page_csp", "module_csp"]) {
    const images = rules.split(`pub fn ${page}(`)[1]?.split("\n}\n")[0].match(/img-src[^;]*/)?.[0] ?? "";
    assert.ok(images.includes("https://*.is.autonavi.com"), page);
  }

  // NIO reports GCJ-02, the database keeps WGS-84, Gaode draws GCJ-02 again.
  const [lat, lng] = [36.651, 117.12];
  const saved = mapCoordsFromGcj02(lat, lng);
  const drawn = mapPoint(saved.lat, saved.lng);
  assert.ok(Math.abs(saved.lng - lng) > 0.003, "the two systems differ by several hundred metres");
  assert.ok(Math.abs(drawn[0] - lat) < 2e-5 && Math.abs(drawn[1] - lng) < 2e-5);
  assert.equal(mapsUrl(lat, lng), "https://uri.amap.com/marker?position=117.12,36.651&coordinate=gaode");
});
