import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { navGroups, pageLabels } from "../apps/web/nav.js";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const names = ["index.html", "features.html", "cars.html", "updates.html", "docs.html", "ai.html", "install.html", "guide.html", "faq.html", "feedback.html"];
const pages = new Map(names.map(name => [name, read(`site/${name}`)]));
test("三套配色用到的图片都在", () => {
  const shots = [...pages.values()].join("").matchAll(/data-shot="([^"]+)"/g);
  const files = new Set([...shots].flatMap(([, name]) => ["nio", "onvo", "firefly"].map(skin => `img/${name.replace("$", skin)}`)));
  assert.ok(files.size > 20);
  for (const file of files) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
});

test("首屏的演示桌面：车图都在，提醒的文字和应用发的一样", () => {
  const demo = pages.get("index.html")!, alerts = read("crates/nio-mated/src/vehicle_alerts.rs");
  const pictures = [...demo.matchAll(/pic: '([^']+)'/g)].map(([, file]) => file);
  assert.equal(pictures.length, 5);
  for (const file of pictures) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
  const shown = demo.match(/const alerts = (.+);/)![1];
  for (const text of ["车辆电量偏低", "车辆未上锁", "车辆已驻车但尚未上锁，请确认后锁车"]) {
    assert.ok(shown.includes(`'${text}'`), text);
    assert.ok(alerts.includes(`"${text}"`), text);
  }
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

test("各页的导航和页尾相同，标出当前页", () => {
  const part = (page: string, tag: RegExp) => page.match(tag)![0].replace(/ aria-current="page"/, "").replace(/\n\s*/g, "");
  const home = pages.get("index.html")!;
  for (const [name, page] of pages) {
    for (const tag of [/<nav class="nav"[\s\S]*?<\/nav>/, /<footer>[\s\S]*?<\/footer>/]) assert.equal(part(page, tag), part(home, tag), name);
    const here = { "guide.html": "docs.html", "ai.html": "docs.html" }[name] ?? name;
    assert.equal(page.match(/<nav class="nav"[\s\S]*? href="([^"]+)" aria-current="page"[\s\S]*?<\/nav>/)?.[1], name === "index.html" ? undefined : here, name);
  }
});

test("以前发出去的主页链接转到现在的页面", () => {
  const script = pages.get("index.html")!.match(/<script>([\s\S]*?)<\/script>/)![1];
  const open = (hash: string) => { let to = ""; runInNewContext(script, { location: { hash, replace(next: string) { to = next; } } }); return to; };
  // 拆页以前主页上的全部位置，首屏、宣传片、隐私和配色还在主页
  for (const id of ["record", "trip", "trip-speed", "cost", "cost-swaps", "mac-look", "mac-look-calm", "android", "android-app", "also", "skins", "brands", "install", "ai", "docker", "updates", "faq"]) {
    const [file, at] = open(`#${id}`).split("#");
    assert.ok(pages.has(file) && file !== "index.html", id);
    if (at) assert.ok(pages.get(file)!.includes(`id="${at}"`), id);
  }
  for (const id of ["", "#film", "#private", "#onvo", "#firefly"]) assert.equal(open(id), "");
});

test("更新页每个版本都链接到自己的发布页", () => {
  const versions = [...pages.get("updates.html")!.matchAll(/<h3>(v[\d.]+)<small>.*?<\/h3>(.*?)<ul>/g)];
  assert.ok(versions.length > 5);
  for (const [, version, link] of versions) assert.ok(link.includes(`href="https://github.com/icekale/nio-mate/releases/tag/${version}"`), version);
});

test("宣传片点了才下载，可以边下边播", () => {
  const page = pages.get("index.html")!;
  const [, ...films] = page.match(/<a class="film" href="([^"]+)" data-film data-tall="([^"]+)"><picture>.*? loading="lazy"/)!;
  assert.doesNotMatch(page, /<video|autoplay|preload/);
  // 索引在最前面，浏览器不用下载完就能开始播放
  for (const name of films) {
    const film = readFileSync(new URL(`../site/${name}`, import.meta.url));
    assert.equal(film.toString("latin1", 4 + film.readUInt32BE(0), 8 + film.readUInt32BE(0)), "moov", name);
  }
});

test("主页的行程没有脚本时也能看，读数和数据一致", () => {
  const page = pages.get("index.html")!;
  const points: number[][] = JSON.parse(page.match(/data-points='([^']+)'/)![1]);
  assert.equal(points.length, 40);
  for (let i = 1; i < points.length; i++) assert.ok(points[i][3] > points[i - 1][3] && points[i][4] <= points[i - 1][4], `${i}`);
  const input = page.match(/<input type="range" min="0" max="39" value="(\d+)"[^>]* hidden>/)!;
  const [x, y, speed, km, soc] = points[Number(input[1])];
  assert.ok(page.includes(`class="here" cx="${x}" cy="${y}"`));
  const shown = (name: string) => page.match(new RegExp(`data-now="${name}">([^<]+)<`))![1];
  assert.deepEqual([shown("speed"), shown("km"), shown("soc")], [String(speed), km.toFixed(1), soc.toFixed(1)]);
});

test("发布时每页的样式和脚本都带同一个版本号，内容不变版本就不变", () => {
  const stamped = () => {
    const dir = mkdtempSync(join(tmpdir(), "nio-site-"));
    try {
      cpSync(new URL("../site", import.meta.url), dir, { recursive: true, filter: file => !/\.(mp4|webp)$/.test(file) });
      execFileSync(process.execPath, [new URL("stamp-site.mjs", import.meta.url).pathname, dir]);
      const files = names.map(name => readFileSync(join(dir, name), "utf8"));
      assert.match(readFileSync(join(dir, "site.css"), "utf8"), /heading\.woff2\?v=[0-9a-f]{8}"/);
      return new Set(files.map(page => ["css", "js"].map(kind => page.match(new RegExp(`site\\.${kind}\\?v=[0-9a-f]{8}"`))![0]).join(" ")));
    } finally { rmSync(dir, { recursive: true }); }
  };
  const once = stamped();
  assert.equal(once.size, 1);
  assert.deepEqual(stamped(), once);
});

// 运行 site.js 并点一下封面，width 是屏幕宽度
function pressCover(width: number) {
  let ready = () => {};
  const now: { shown?: EventTarget & { src?: string }; plays: number } = { plays: 0 };
  const element = (more = {}) => Object.assign(new EventTarget(), { replaceWith(next: EventTarget) { now.shown = next; }, focus() {}, load() {}, async play() { now.plays++; } }, more);
  const cover = element({ href: "film.mp4", dataset: { tall: "film-tall.mp4" } });
  runInNewContext(read("site/site.js"), {
    document: { documentElement: { dataset: {} }, createElement: () => element(), querySelectorAll: (what: string) => what === "[data-film]" ? [cover] : [] },
    location: { hash: "" }, localStorage: { getItem() {}, setItem() {} }, setTimeout: (run: () => void) => run(),
    matchMedia: (query: string) => ({ matches: width <= Number(query.match(/max-width: (\d+)px/)![1]) }),
    addEventListener: (name: string, run: () => void) => { if (name === "DOMContentLoaded") ready = run; },
  });
  ready();
  cover.dispatchEvent(new Event("click"));
  return { now, cover, film: now.shown! };
}

test("手机上放竖屏版，其他屏幕放横屏版", () => {
  assert.equal(pressCover(390).film.src, "film-tall.mp4");
  assert.equal(pressCover(1280).film.src, "film.mp4");
});

test("宣传片读取中断会自己重试，一直不行就换回封面", () => {
  const { now, cover, film } = pressCover(390);
  film.dispatchEvent(new Event("error"));
  assert.equal(now.shown, film);
  assert.equal(now.plays, 2);
  for (let i = 0; i < 5 && now.shown === film; i++) film.dispatchEvent(new Event("error"));
  assert.equal(now.shown, cover);
});

test("各页和给 AI 的安装命令与 README 一致", () => {
  const words = (text: string) => text.replace(/\\\n/g, " ").trim().split(/\s+/).sort().join(" ");
  const commands = (text: string) => [...text.matchAll(/docker run -d[\s\S]*?nio-mate:latest/g)].map(([command]) =>
    // 局域网访问的命令只有端口和访问密码不同
    words(command.replace(/ -p 17861:17861 \\\n\s+-e NIO_WEB_PASSWORD='[^']+'/, " -p 127.0.0.1:17861:17861")));
  const [expected] = commands(read("README.md"));
  const shown = [...pages.values()].flatMap(commands);
  assert.equal(shown.length, 3);
  for (const command of shown) assert.equal(command, expected);
  const compose = pages.get("install.html")!.match(/id="compose"[^>]*>([\s\S]*?)<\/pre>/)![1];
  for (const part of ["/tmp:rw,nosuid,nodev,mode=1777,size=64m", "no-new-privileges:true", "nio-mate-data:/data", "nio-mate-keys:/keys", "ghcr.io/icekale/nio-mate:latest"]) {
    assert.ok(expected.includes(part) && compose.includes(part), part);
  }
});

test("各页发给 AI 的话相同，里面的网址打得开", () => {
  const asks = [...pages.values()].flatMap(page => [...page.matchAll(/id="ai-prompt">([^<]+)</g)].map(([, ask]) => ask));
  assert.equal(asks.length, 3);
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

// 运行接收函数并提交一次，GitHub 换成假的。返回答复和向 GitHub 发了什么
async function submit(form: object, { origin = "https://niomate.net", recent = [] as object[], broken = "" } = {}) {
  let run!: (event: object) => void;
  const calls: { method: string; path: string; body: any; token: string }[] = [];
  runInNewContext(read("deploy/edgeone/feedback.js"), {
    Response, console: { error() {} }, env: { githubToken: "test-token" },
    addEventListener: (_: string, listen: typeof run) => { run = listen; },
    async fetch(url: string, { method, body, headers }: { method: string; body?: string; headers: Record<string, string> }) {
      const path = url.replace("https://api.github.com/repos/icekale/nio-mate-feedback/", "");
      calls.push({ method, path, body: body && JSON.parse(body), token: headers.authorization });
      if (broken && path.startsWith(broken)) return new Response("{}", { status: 500 });
      return Response.json(method === "GET" ? recent : { number: 7 });
    },
  });
  const request = new Request("https://niomate.net/api/feedback", { method: "POST", body: JSON.stringify(form), headers: { origin } });
  const response: Response = await new Promise(done => run({ request, respondWith: done }));
  return { status: response.status, allow: response.headers.get("access-control-allow-origin"), reply: await response.json() as { number?: number; lost?: number; error?: string }, calls };
}

test("反馈存进私有仓库，别人写的内容按原样显示", async () => {
  const { status, reply, calls } = await submit({ text: "首页打不开\n![x](https://a.test/x.png) @someone <b> #12", app: "Mac 版", contact: "微信\n- 假的一行" });
  assert.deepEqual([status, reply], [200, { number: 7, lost: 0 }]);
  const issue = calls.at(-1)!;
  assert.deepEqual([issue.method, issue.path, issue.token, issue.body.title], ["POST", "issues", "Bearer test-token", "首页打不开"]);
  assert.ok(issue.body.body.includes("\\!\\[x\\]\\(https\\:"));
  assert.doesNotMatch(issue.body.body, /@someone|[^\\]<b|#12/);
  assert.match(issue.body.body, /- 安装方式：Mac 版\n- 版本号：没有填\n- 品牌车型：没有填\n- 联系方式：微信 \\- 假的一行$/);
});

test("截图最多三张，只收 JPEG，传不上去时照样收下文字", async () => {
  const form = { text: "看图", shots: ["/9j/AAA=", "iVBORw0KGgo=", "/9j/BBB="] };
  const good = await submit(form);
  assert.deepEqual(good.calls.filter(call => call.method === "PUT").map(call => call.body.content), ["/9j/AAA=", "/9j/BBB="]);
  assert.equal(good.calls.at(-1)!.body.body.match(/!\[截图\]\(https:\/\/github\.com\/icekale\/nio-mate-feedback\/blob\/main\/shots\//g)!.length, 2);
  const bad = await submit(form, { broken: "contents/" });
  assert.deepEqual(bad.reply, { number: 7, lost: 2 });
  assert.match(bad.calls.at(-1)!.body.body, /另有 2 张截图没有保存成功/);
  assert.equal((await submit({ text: "看图", shots: Array(5).fill("/9j/AAA=") })).calls.filter(call => call.method === "PUT").length, 3);
});

test("空的、自动填表的、别的网站发来的和一小时内太多的反馈都不收", async () => {
  const at = (minutes: number) => Array(20).fill({ created_at: new Date(Date.now() - minutes * 60e3).toISOString() });
  for (const [form, options, status] of [
    [{ text: "  " }, {}, 400], [{}, {}, 400], [{ text: "广告", trap: "x" }, {}, 400],
    [{ text: "问题" }, { origin: "https://a.test" }, 403], [{ text: "问题" }, { recent: at(30) }, 429], [{ text: "问题" }, { broken: "issues" }, 502],
  ] as const) {
    const got = await submit(form, options);
    assert.equal(got.status, status);
    assert.equal(got.reply.number, undefined);
    assert.ok(got.calls.every(call => call.method === "GET"));
  }
  assert.equal((await submit({ text: "问题" }, { recent: at(90) })).status, 200);
});

test("反馈页和接收函数的地址、字段一致，用 http 打开也能提交", async () => {
  const page = pages.get("feedback.html")!, receiver = read("deploy/edgeone/feedback.js");
  assert.match(page, /<form id="form" action="https:\/\/niomate\.net\/api\/feedback" hidden>/);
  const fields = new Set([...page.matchAll(/<(?:input|textarea)[^>]* name="([^"]+)"/g)].map(([, name]) => name));
  for (const name of fields) assert.ok(receiver.includes(`'${name}'`), name);
  assert.equal(fields.size, 6);
  for (const origin of ["https://niomate.net", "http://niomate.net"]) assert.equal((await submit({ text: "问题" }, { origin })).allow, origin);
  assert.equal((await submit({ text: "问题" }, { origin: "https://a.test" })).allow, null);
});

test("从应用打开反馈页时，带来的安装方式都能选上", () => {
  const page = pages.get("feedback.html")!, known = page.match(/way = \{([^}]+)\}/)![1]!;
  const ways = [...known.matchAll(/(\w+): '([^']+)'/g)];
  assert.deepEqual(ways.map(([, id]) => id), ["mac", "docker", "android"]);
  for (const [, id, label] of ways) assert.ok(page.includes(`name="app" value="${label}"`), id);
});
