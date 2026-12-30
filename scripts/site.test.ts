import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const page = read("site/index.html");

test("主页三套配色用到的图片都在", () => {
  const shots = [...page.matchAll(/data-shot="([^"]+)"/g)].flatMap(([, name]) =>
    ["nio", "onvo", "firefly"].map(skin => `img/${name.replace("$", skin)}`));
  const files = [...page.matchAll(/(?:src|srcset|href)="((?:img|font)\/[^"]+|icon\.svg)"|url\("(font\/[^"]+)"\)/g)].map(([, a, b]) => a ?? b);
  assert.ok(shots.length > 20);
  for (const file of new Set([...shots, ...files])) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
});

test("主页和给 AI 的说明里的安装命令与 README 一致", () => {
  const words = (text: string) => text.replace(/\\\n/g, " ").trim().split(/\s+/).sort().join(" ");
  const commands = (text: string) => [...text.matchAll(/docker run -d[\s\S]*?nio-mate:latest/g)].map(([command]) => words(command));
  const [expected] = commands(read("README.md"));
  const shown = commands(page);
  assert.equal(shown.length, 2);
  for (const command of shown) assert.equal(command, expected);
});
