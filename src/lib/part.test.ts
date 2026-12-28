import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { part } from "./part";

test("页面代码下载完就直接显示内容，下载失败时说明原因", async () => {
  const Trips = part(async () => ({ days }: { days: number }) => createElement("p", null, `${days} 天的行程`));
  await Trips.ready();
  assert.equal(renderToStaticMarkup(createElement(Trips, { days: 3 })), "<p>3 天的行程</p>");

  const broken = part(() => Promise.reject(new TypeError("Failed to fetch dynamically imported module")));
  await assert.rejects(broken.ready(), /页面没有载入完整，请刷新后重试/);
});
