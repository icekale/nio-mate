import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const names = ["index.html", "docs.html", "install.html"];
const pages = new Map(names.map(name => [name, read(`site/${name}`)]));
const home = pages.get("index.html")!;

test("主页三套配色用到的图片都在", () => {
  const shots = [...home.matchAll(/data-shot="([^"]+)"/g)].flatMap(([, name]) =>
    ["nio", "onvo", "firefly"].map(skin => `img/${name.replace("$", skin)}`));
  assert.ok(shots.length > 20);
  for (const file of new Set(shots)) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
});

test("各页的文件、链接和复制按钮都有对应的内容", () => {
  for (const [name, page] of pages) {
    const links = [...page.matchAll(/(?:src|srcset|href)="([^":]+)"/g)].map(([, link]) => link);
    for (const link of new Set(links)) {
      const [file, id] = link.split("#");
      assert.ok(existsSync(new URL(`../site/${file || name}`, import.meta.url)), `${name}: ${link}`);
      if (id) assert.ok(pages.get(file || name)!.includes(`id="${id}"`), `${name}: ${link}`);
    }
    for (const [, id] of page.matchAll(/data-copy="([^"]+)"/g)) assert.ok(page.includes(`id="${id}"`), `${name}: ${id}`);
  }
});

test("各页和给 AI 的安装命令与 README 一致", () => {
  const words = (text: string) => text.replace(/\\\n/g, " ").trim().split(/\s+/).sort().join(" ");
  const commands = (text: string) => [...text.matchAll(/docker run -d[\s\S]*?nio-mate:latest/g)].map(([command]) =>
    // 局域网访问的命令只有端口和访问密码不同
    words(command.replace(/ -p 17861:17861 \\\n\s+-e NIO_WEB_PASSWORD='[^']+'/, " -p 127.0.0.1:17861:17861")));
  const [expected] = commands(read("README.md"));
  const shown = [...pages.values(), read("site/install.txt")].flatMap(commands);
  assert.equal(shown.length, 4);
  for (const command of shown) assert.equal(command, expected);
  const compose = pages.get("install.html")!.match(/id="compose"[^>]*>([\s\S]*?)<\/pre>/)![1];
  for (const part of ["/tmp:rw,nosuid,nodev,mode=1777,size=64m", "no-new-privileges:true", "nio-mate-data:/data", "nio-mate-keys:/keys", "ghcr.io/icekale/nio-mate:latest"]) {
    assert.ok(expected.includes(part) && compose.includes(part), part);
  }
});
