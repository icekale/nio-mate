import assert from "node:assert/strict";
import test from "node:test";
import {
  clampWindowBounds,
  DEFAULT_WINDOW_SIZE,
  MIN_WINDOW_SIZE,
  parseWindowBounds,
} from "./window-state.js";

const primary = { x: 0, y: 25, width: 1440, height: 875 };
const secondary = { x: 1440, y: 0, width: 1920, height: 1080 };

test("parseWindowBounds rejects incomplete or invalid data", () => {
  assert.deepEqual(parseWindowBounds({ x: 10, y: 20, width: 1180, height: 790 }), {
    x: 10, y: 20, width: 1180, height: 790,
  });
  assert.deepEqual(parseWindowBounds({ x: 10.4, y: 20.6, width: 1180.2, height: 790.8 }), {
    x: 10, y: 21, width: 1180, height: 791,
  });
  assert.equal(parseWindowBounds(null), null);
  assert.equal(parseWindowBounds({ x: 0, y: 0, width: 0, height: 100 }), null);
  assert.equal(parseWindowBounds({ x: 0, y: 0, width: 100 }), null);
  assert.equal(parseWindowBounds({ x: "0", y: 0, width: 100, height: 100 }), null);
});

test("no saved state or off-screen state falls back to a centered default-size window", () => {
  const fresh = clampWindowBounds(null, [primary]);
  assert.equal(fresh.width, DEFAULT_WINDOW_SIZE.width);
  assert.equal(fresh.height, DEFAULT_WINDOW_SIZE.height);
  assert.equal(fresh.x, undefined);
  assert.equal(fresh.y, undefined);

  const offscreen = clampWindowBounds({ x: 5000, y: 5000, width: 1180, height: 790 }, [primary]);
  assert.equal(offscreen.x, undefined);
  assert.equal(offscreen.y, undefined);
  assert.equal(offscreen.width, 1180);
  assert.equal(offscreen.height, 790);
});

test("saved bounds on screen are preserved and clamped into the work area", () => {
  const same = clampWindowBounds({ x: 100, y: 80, width: 1180, height: 790 }, [primary]);
  assert.deepEqual(same, { x: 100, y: 80, width: 1180, height: 790 });

  const draggedOff = clampWindowBounds({ x: 400, y: 500, width: 1180, height: 790 }, [primary]);
  assert.deepEqual(draggedOff, { x: 260, y: 110, width: 1180, height: 790 });

  const tiny = clampWindowBounds({ x: 0, y: 0, width: 300, height: 200 }, [primary]);
  assert.equal(tiny.width, MIN_WINDOW_SIZE.width);
  assert.equal(tiny.height, MIN_WINDOW_SIZE.height);
  assert.equal(tiny.x, 0);
  assert.equal(tiny.y, 25);
});

test("saved bounds on a secondary display stay on that display", () => {
  const onSecondary = clampWindowBounds({ x: 1500, y: 100, width: 1180, height: 790 }, [primary, secondary]);
  assert.deepEqual(onSecondary, { x: 1500, y: 100, width: 1180, height: 790 });
});

test("windows larger than the display are shrunk to the work area", () => {
  const huge = clampWindowBounds({ x: 0, y: 0, width: 4000, height: 3000 }, [primary]);
  assert.deepEqual(huge, { x: 0, y: 25, width: 1440, height: 875 });
});
