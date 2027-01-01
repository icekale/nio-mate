import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { BrandPicture } from "../src/components/CarPicture";
import { NioAccountPanel } from "../src/components/NioAccountPanel";
import type { AccountStatus } from "../src/lib/nio-account";

const signedOut: AccountStatus = { loggedIn: false, expiresAt: null, lastRenewedAt: null, message: "", cars: [], vehicleId: null, vehicleError: "", brand: "nio", accounts: [] };

test("Mac 版第一次登录不预选品牌，选了才能填手机号", () => {
  Object.assign(globalThis, { window: { nioAccount: {} } });
  try {
    const page = renderToStaticMarkup(createElement(NioAccountPanel, { status: signedOut, onChange: () => {} }));
    assert.deepEqual([...page.matchAll(/role="radio" aria-checked="(\w+)"[^>]*>([^<]+)</g)].map(([, on, name]) => [name, on]), [["蔚来", "false"], ["乐道", "false"], ["萤火虫", "false"]]);
    assert.doesNotMatch(page, /<input|获取验证码|密码登录/);
  } finally {
    Reflect.deleteProperty(globalThis, "window");
  }
});

test("单独的登录窗口也不预选品牌，标题不写蔚来", () => {
  const page = readFileSync(new URL("../src-tauri/dist/login.html", import.meta.url), "utf8");
  assert.equal(page.match(/data-brand="\w+" role="radio" aria-checked="false"/g)?.length, 3);
  assert.match(page, /<form id="login-form" hidden>/);
  const window = readFileSync(new URL("../src-tauri/src/commands.rs", import.meta.url), "utf8");
  for (const title of [page.match(/<title>(.*)<\/title>/)?.[1], page.match(/<h1>(.*)<\/h1>/)?.[1], window.match(/\.title\(crate::words::say\("(.*)"\)\)/)?.[1]]) assert.equal(title, "登录账号");
});

test("登录页的车图是所选品牌的车，没选时三个品牌都有", () => {
  const cars = (brand?: "nio" | "onvo" | "firefly") => [...renderToStaticMarkup(createElement(BrandPicture, { brand })).matchAll(/src="\/cars\/(\w+)\.webp"/g)].map(([, model]) => model);
  assert.deepEqual(cars(), ["ES6", "L90", "Firefly"]);
  assert.deepEqual([cars("nio"), cars("onvo"), cars("firefly")], [["ES6"], ["L90"], ["Firefly"]]);
});
