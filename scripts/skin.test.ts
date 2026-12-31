import assert from "node:assert/strict";
import test from "node:test";
import { chooseSkin, dressLogin, followBrand, readChoice, showSkin } from "../apps/web/skin.js";

function page(run: (shown: () => string | undefined, saved: Map<string, string>) => void) {
  const saved = new Map<string, string>();
  const dataset: Record<string, string> = {};
  Object.assign(globalThis, {
    localStorage: { getItem: (key: string) => saved.get(key) ?? null, setItem: (key: string, value: string) => saved.set(key, value) },
    document: { documentElement: { dataset }, querySelector: () => null },
  });
  try {
    run(() => { delete dataset.skin; showSkin(); return dataset.skin; }, saved);
  } finally {
    Reflect.deleteProperty(globalThis, "localStorage");
    Reflect.deleteProperty(globalThis, "document");
  }
}

test("没有选过皮肤时跟随登录账号的品牌", () => page(shown => {
  assert.equal(shown(), "nio");
  followBrand("onvo");
  assert.equal(shown(), "onvo");
}));

test("自己选的皮肤下次打开仍然生效，换账号也不变；不认识的值按没有选过处理", () => page((shown, saved) => {
  chooseSkin("firefly");
  followBrand("onvo");
  assert.equal(shown(), "firefly");
  chooseSkin("auto");
  assert.equal(shown(), "onvo");
  saved.set("nio-skin", "gone");
  assert.equal(readChoice(), "auto");
}));

test("登录页跟着正在登录的品牌换，离开后回到这台设备自己的皮肤", () => page((shown, saved) => {
  chooseSkin("nio");
  dressLogin("onvo");
  assert.equal(shown(), "onvo");
  dressLogin("");
  assert.equal(shown(), "nio");
  assert.equal(saved.get("nio-skin"), "nio");
}));
