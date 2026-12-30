import assert from "node:assert/strict";
import test from "node:test";
import { chooseSkin, readSkin, showSkin } from "../apps/web/skin.js";

test("选好的皮肤下次打开仍然生效，不认识的值用默认皮肤", () => {
  const saved = new Map<string, string>();
  const dataset: Record<string, string> = {};
  Object.assign(globalThis, {
    localStorage: { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => saved.set(key, value) },
    document: { documentElement: { dataset }, querySelector: () => null },
  });
  try {
    assert.equal(readSkin(), "nio");
    chooseSkin("firefly");
    assert.equal(dataset.skin, "firefly");
    delete dataset.skin;
    showSkin();
    assert.equal(dataset.skin, "firefly");
    saved.set("nio-skin", "gone");
    assert.equal(readSkin(), "nio");
  } finally {
    Reflect.deleteProperty(globalThis, "localStorage");
    Reflect.deleteProperty(globalThis, "document");
  }
});
