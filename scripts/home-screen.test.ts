import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url));

test("添加到主屏幕后全屏打开，登录前后的页面写法一样", () => {
  const guards = read("crates/nio-api/src/guards.rs").toString().replaceAll('\\"', '"');
  for (const page of [read("apps/web/index.html").toString(), guards]) {
    for (const tag of [
      '<link rel="apple-touch-icon" href="/apple-touch-icon.png">',
      '<link rel="manifest" href="/manifest.webmanifest">',
      '<meta name="apple-mobile-web-app-capable" content="yes">',
      '<meta name="apple-mobile-web-app-title" content="NIO Mate">',
    ]) assert.ok(page.includes(tag), tag);
  }
});

test("应用清单从首页全屏打开，图标都在，尺寸和写的一样", () => {
  const manifest = JSON.parse(read("apps/web/manifest.webmanifest").toString()) as { name: string; start_url: string; display: string; icons: { src: string; sizes: string; type: string }[] };
  assert.deepEqual([manifest.name, manifest.start_url, manifest.display], ["NIO Mate", "/", "standalone"]);
  assert.deepEqual(manifest.icons.map(icon => icon.type), ["image/svg+xml", "image/png"]);
  for (const { src, sizes, type } of manifest.icons) {
    const file = read(`apps/web${src}`);
    if (type === "image/png") assert.equal(`${file.readUInt32BE(16)}x${file.readUInt32BE(20)}`, sizes);
  }
});
