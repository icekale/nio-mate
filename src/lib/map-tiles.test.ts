import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import { TILE_SIZE, tilesFor, toWorld } from "../../apps/web/modules/core.js";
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

test("maps show the next level's tiles at half size, in both kinds of map", () => {
  // Gaode draws these labels for high-density screens: at full size they come out twice as large.
  assert.equal(MAP_TILES.tileSize, 128);
  assert.equal(MAP_TILES.zoomOffset, 1);

  const [width, height, zoom] = [640, 360, 15];
  const spot = toWorld(36.651, 117.12);
  const [left, top] = [spot.x * 256 * 2 ** zoom - width / 2, spot.y * 256 * 2 ** zoom - height / 2];
  const tiles = tilesFor(left, top, width, height, zoom);
  const middle = tiles.filter(({ x, y }) => x <= width / 2 && x + TILE_SIZE > width / 2 && y <= height / 2 && y + TILE_SIZE > height / 2);
  assert.equal(middle.length, 1, "one tile under the middle of the view");
  const asked = new URL(middle[0].url).searchParams;
  assert.deepEqual(["x", "y", "z"].map((name) => Number(asked.get(name))),
    [Math.floor(spot.x * 2 ** 16), Math.floor(spot.y * 2 ** 16), 16]);

  // No gap at the edges, and the stylesheet draws each picture at the size they are laid out for.
  assert.ok(Math.min(...tiles.map(({ x }) => x)) <= 0 && Math.max(...tiles.map(({ x }) => x)) + TILE_SIZE >= width);
  assert.ok(Math.min(...tiles.map(({ y }) => y)) <= 0 && Math.max(...tiles.map(({ y }) => y)) + TILE_SIZE >= height);
  const styles = fs.readFileSync(new URL("../../apps/web/modules/modules.css", import.meta.url), "utf8");
  for (const name of ["map-tiles", "pick-tiles"])
    assert.match(styles, new RegExp(`\\.${name} img \\{[^}]*width: ${TILE_SIZE}px; height: ${TILE_SIZE}px;`));
});
