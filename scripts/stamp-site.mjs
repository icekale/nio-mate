// 发布主页前运行：把共用文件换成带内容版本的名字，例如 site.1a2b3c4d.css，最近几版也一起放上去。
// 页面和样式各自缓存十分钟，刚发布时会有人拿到旧页面。旧页面要的还是旧名字，必须仍然取得到旧内容，否则排版会错位。
// 版本不能写成 site.css?v=1a2b3c4d：GitHub Pages 不看问号后面的内容，旧页面会取到新样式。
// 只改发布用的那一份，不要在自己的工作目录里提交结果。在仓库根目录运行，用法：node scripts/stamp-site.mjs site
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const site = process.argv[2];
const shared = ["site.css", "site.js", "desk.css", "desk.js", "drive.css", "drive.js", "egg-nio.js", "egg-onvo.js", "egg-firefly.js"], font = "font/heading.woff2";
const git = (...args) => execFileSync("git", args, { maxBuffer: 1 << 26, stdio: ["ignore", "pipe", "ignore"] });
const named = (file, content) => file.replace(/(?=\.\w+$)/, `.${createHash("sha256").update(content).digest("hex").slice(0, 8)}`);

function swap(name, text, from, to) {
  if (text.split(from).length !== 2) throw new Error(`${name} 里应该正好有一处 ${from}`);
  return text.replace(from, to);
}

// 写好一版的共用文件，返回每个文件的新名字。先换样式里的字体地址，字体变了，样式的名字也跟着变
function publish(files, read) {
  const type = read(font), face = named(font, type);
  writeFileSync(join(site, face), type);
  return files.map(file => {
    const content = file === "site.css" ? swap(file, read(file).toString(), `url("${font}")`, `url("${face}")`) : read(file);
    writeFileSync(join(site, named(file, content)), content);
    return [file, named(file, content)];
  });
}

// 主线上最近十次改动共用文件后的样子，当时还没有的文件不用放
for (const commit of git("log", "--first-parent", "-10", "--format=%H", "--", ...[...shared, font].map(file => `site/${file}`)).toString().split("\n").filter(Boolean)) {
  const had = new Set(git("ls-tree", "-r", "--name-only", commit, "site/").toString().split("\n"));
  publish(shared.filter(file => had.has(`site/${file}`)), file => git("show", `${commit}:site/${file}`));
}

const latest = publish(shared, file => readFileSync(join(site, file)));
// 英文页在 en/ 里，用的是上一级的同一份文件。首屏的桌面只有主页有，会动的公路和三个彩蛋只有更新页有
const only = { desk: "index.html", drive: "updates.html", egg: "updates.html" };
for (const [folder, up] of [["", ""], ["en", "../"]]) {
  for (const page of readdirSync(join(site, folder)).filter(name => name.endsWith(".html"))) {
    const path = join(site, folder, page), used = latest.filter(([file]) => (only[file.split(/[.-]/)[0]] ?? page) === page);
    writeFileSync(path, used.reduce((text, [file, name]) => swap(path, text, `="${up}${file}"`, `="${up}${name}"`), readFileSync(path, "utf8")));
  }
}
