import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { navGroups, pageLabels } from "../apps/web/nav.js";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const names = ["index.html", "docs.html", "ai.html", "install.html", "guide.html", "faq.html"];
const pages = new Map(names.map(name => [name, read(`site/${name}`)]));
test("三套配色用到的图片都在", () => {
  const shots = [...pages.values()].join("").matchAll(/data-shot="([^"]+)"/g);
  const files = new Set([...shots].flatMap(([, name]) => ["nio", "onvo", "firefly"].map(skin => `img/${name.replace("$", skin)}`)));
  assert.ok(files.size > 20);
  for (const file of files) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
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

test("宣传片点了才下载，可以边下边播", () => {
  const page = pages.get("index.html")!;
  const [, file] = page.match(/<a class="film" href="([^"]+)" data-film><img [^>]*loading="lazy"/)!;
  assert.doesNotMatch(page, /<video|autoplay|preload/);
  // 索引在最前面，浏览器不用下载完就能开始播放
  const film = readFileSync(new URL(`../site/${file}`, import.meta.url));
  assert.equal(film.toString("latin1", 4 + film.readUInt32BE(0), 8 + film.readUInt32BE(0)), "moov");
});

test("各页和给 AI 的安装命令与 README 一致", () => {
  const words = (text: string) => text.replace(/\\\n/g, " ").trim().split(/\s+/).sort().join(" ");
  const commands = (text: string) => [...text.matchAll(/docker run -d[\s\S]*?nio-mate:latest/g)].map(([command]) =>
    // 局域网访问的命令只有端口和访问密码不同
    words(command.replace(/ -p 17861:17861 \\\n\s+-e NIO_WEB_PASSWORD='[^']+'/, " -p 127.0.0.1:17861:17861")));
  const [expected] = commands(read("README.md"));
  const shown = [...pages.values()].flatMap(commands);
  assert.equal(shown.length, 4);
  for (const command of shown) assert.equal(command, expected);
  const compose = pages.get("install.html")!.match(/id="compose"[^>]*>([\s\S]*?)<\/pre>/)![1];
  for (const part of ["/tmp:rw,nosuid,nodev,mode=1777,size=64m", "no-new-privileges:true", "nio-mate-data:/data", "nio-mate-keys:/keys", "ghcr.io/icekale/nio-mate:latest"]) {
    assert.ok(expected.includes(part) && compose.includes(part), part);
  }
});

test("各页发给 AI 的话相同，里面的网址打得开", () => {
  const asks = [...pages.values()].flatMap(page => [...page.matchAll(/id="ai-prompt">([^<]+)</g)].map(([, ask]) => ask));
  assert.equal(asks.length, 4);
  assert.equal(new Set(asks).size, 1);
  assert.ok(pages.has(asks[0].match(/https:\/\/niomate\.net\/(\S+)/)![1]));
});

test("功能说明里的入口和应用的菜单一致", () => {
  const paths = [...pages.get("guide.html")!.matchAll(/class="path">([^<]+)</g)].map(([, path]) => path.split(" → "));
  assert.ok(paths.length > 15);
  for (const [group, list] of paths) {
    if (!list) continue; // 只有 Mac 才有的，不在菜单里
    const pagesIn = navGroups.find(({ label }) => label === group)?.pages.map(page => pageLabels[page]) ?? [];
    for (const page of list.split("、")) assert.ok(pagesIn.includes(page), `${group} → ${page}`);
  }
});
