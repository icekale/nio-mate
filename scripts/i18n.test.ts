import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";
import ts from "typescript";

const root = new URL("../", import.meta.url);
const read = (file: string) => readFileSync(new URL(file, root), "utf8");
const table: { nioWords: Record<string, string>; nioServerWords: Record<string, string> } = runInNewContext(`window = {}; ${read("apps/web/lang/en.js")}; window`);
const files = execFileSync("git", ["ls-files", "-co", "--exclude-standard", "src", "apps/web", "src-tauri/dist"], { cwd: root, encoding: "utf8" })
  .split("\n").filter(file => /\.(tsx?|js)$/.test(file) && !/test\.ts$|\.d\.ts$|\/lang\//.test(file));
const HAN = /[\u4e00-\u9fff]/;

/** t`…`、say`…` 的原文，值的位置写成 {0}、{1} */
const sentences = files.flatMap(file => {
  const found: string[] = [];
  const source = ts.createSourceFile(file, read(file), ts.ScriptTarget.Latest, true, file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const visit = (node: ts.Node): void => {
    if (ts.isTaggedTemplateExpression(node) && /^(t|say)$/.test(node.tag.getText())) {
      const { template } = node;
      found.push(ts.isTemplateExpression(template) ? template.head.text + template.templateSpans.map((span, i) => `{${i}}${span.literal.text}`).join("") : template.text);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return found;
});
const html = ["apps/web/index.html", "src-tauri/dist/login.html"].flatMap(file =>
  [...read(file).matchAll(/>([^<>]*[\u4e00-\u9fff][^<>]*)<|(?:aria-label|placeholder|title|alt)="([^"]*[\u4e00-\u9fff][^"]*)"/g)].map(([, text, attribute]) => (text ?? attribute)!.trim()));

test("界面上的每句话都有英文，译文里没有剩下中文", () => {
  const known = (text: string) => table.nioWords[text] ?? table.nioWords[text.split("‖")[0]!];
  assert.ok(sentences.length > 2500);
  assert.deepEqual([...new Set([...sentences, ...html])].filter(text => HAN.test(text) && known(text) === undefined), []);
  // 原样引用的几处：手机应用里的按钮名和蔚来返回的原话
  const quoted = /“我的奖励”|"我的奖励"|"用户名不能为空"|Web服务/;
  for (const words of [table.nioWords, table.nioServerWords]) {
    assert.deepEqual(Object.values(words).filter(text => HAN.test(text) && !quoted.test(text)), []);
  }
});

test("译文用到的值和原文一样多，不会漏掉数字", () => {
  const values = (text: string) => [...new Set([...text.matchAll(/\{(\d+)/g)].map(([, n]) => n))].sort().join();
  // 英文的语序不同，第二个值带上了第一个
  const moved = new Set(["按近 {0} 天{1} 次行程推算"]);
  for (const words of [table.nioWords, table.nioServerWords]) {
    for (const [source, text] of Object.entries(words)) if (!moved.has(source)) assert.equal(values(text), values(source), source);
  }
});

test("页面和服务把同一句话译成一样的英文", async () => {
  Object.assign(globalThis, table);
  try {
    const { fromServer, t, tParts } = await import(`../apps/web/i18n.js?${"english"}`) as typeof import("../apps/web/i18n.js");
    // 同一份例子也用来检查 crates/nio-core/src/words.rs
    for (const [source, text] of JSON.parse(read("fixtures/lang/cases.json")) as Array<[string, string]>) assert.equal(fromServer(source), text);
    assert.equal(t`${1} 天前`, "1 day ago");
    assert.equal(t`${3} 天前`, "3 days ago");
    assert.equal(t`${12} 月 ${31} 日`, "Dec 31");
    assert.equal(t`第 ${2} 次换电`, "2nd swap");
    assert.equal(t`累计行驶 ${2} 万公里`, "20,000 km driven");
    assert.equal(t`没有译文 ${1}`, "没有译文 1");
    const input = { page: "element" };
    assert.deepEqual(tParts`从${input}`, ["From", input]);
  } finally {
    Reflect.deleteProperty(globalThis, "nioWords");
    Reflect.deleteProperty(globalThis, "nioServerWords");
  }
});

test("没有选语言时跟随系统，中文不下载译文", () => {
  const open = (saved: string | null, system: string) => {
    const documentElement = { lang: "" }, written: string[] = [];
    runInNewContext(read("apps/web/lang/pick.js"), { localStorage: { getItem: () => saved }, navigator: { language: system }, document: { documentElement, write: (text: string) => written.push(text) } });
    return [documentElement.lang, written.length];
  };
  assert.deepEqual(open(null, "zh-CN"), ["zh-CN", 0]);
  assert.deepEqual(open(null, "zh-Hant-HK"), ["zh-CN", 0]);
  assert.deepEqual(open(null, "en-GB"), ["en", 1]);
  assert.deepEqual(open(null, "de-DE"), ["en", 1]);
  assert.deepEqual(open("zh", "en-US"), ["zh-CN", 0]);
  assert.deepEqual(open("en", "zh-CN"), ["en", 1]);
});

test("每个页面都先选语言再运行程序，服务器上的路径都在", () => {
  for (const page of ["index.html", "tray.html", "apps/web/index.html", "apps/web/modules/index.html", "apps/web/react/index.html", "src-tauri/dist/login.html"]) {
    const text = read(page);
    assert.ok(text.includes('<script src="/lang/pick.js"></script>'), page);
    assert.ok(text.indexOf("/lang/pick.js") < text.indexOf('type="module"'), page);
  }
  assert.match(read("scripts/build-tauri.mjs"), /"i18n\.js"[\s\S]*path\.join\(web, "lang"\)/);
  const docker = read("apps/session/Dockerfile.rust");
  assert.match(docker, /COPY .*apps\/web\/i18n\.js.* apps\/web\//);
  assert.match(docker, /COPY apps\/web\/lang\/en\.js apps\/web\/lang\/en\.js/);
});

test("Mac 系统小组件自己写的文字都有英文", async () => {
  const script: string = "./mac-widget.mjs";
  const { english } = await import(script) as { english: Record<string, string> };
  const swift = read("apps/mac-widget/Widget.swift").replace(/^\s*\/\/.*$/gm, "");
  const written = [...swift.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(([, text]) => text!.replace(/\\\([^)]*\)/g, "%@"));
  const named = [...read("apps/mac-widget/Metadata.appintents/extract.actionsdata").matchAll(/"key": "([^"]+)"/g)].map(([, text]) => text!);
  const found = [...new Set([...written, ...named])].filter(text => HAN.test(text));
  assert.ok(found.length > 8);
  assert.deepEqual(found.sort(), Object.keys(english).sort());
  assert.deepEqual(Object.values(english).filter(text => HAN.test(text)), []);
});
