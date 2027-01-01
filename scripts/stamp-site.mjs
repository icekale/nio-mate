// 发布主页前运行：给共用文件的地址加上内容版本，例如 site.css?v=1a2b3c4d。
// 页面和样式各自缓存十分钟，不加的话，刚发布时旧页面会配上新样式，按钮错位。
// 只改发布用的那一份，不要在自己的工作目录里提交结果。用法：node scripts/stamp-site.mjs site
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const site = process.argv[2];
const version = file => createHash("sha256").update(readFileSync(join(site, file))).digest("hex").slice(0, 8);

function stamp(file, from, to) {
  const text = readFileSync(join(site, file), "utf8");
  if (text.split(from).length !== 2) throw new Error(`${file} 里应该正好有一处 ${from}`);
  writeFileSync(join(site, file), text.replace(from, to));
}

// 先改样式里的字体地址，字体变了，样式的版本也跟着变
stamp("site.css", 'url("font/heading.woff2")', `url("font/heading.woff2?v=${version("font/heading.woff2")}")`);
const shared = ["site.css", "site.js", "desk.css", "desk.js"].map(file => [file, version(file)]);
// 英文页在 en/ 里，用的是上一级的同一份文件。首屏的桌面只有主页有
for (const [folder, up] of [["", ""], ["en", "../"]]) {
  for (const page of readdirSync(join(site, folder)).filter(name => name.endsWith(".html"))) {
    for (const [file, v] of shared) if (page === "index.html" || !file.startsWith("desk.")) stamp(join(folder, page), `="${up}${file}"`, `="${up}${file}?v=${v}"`);
  }
}
