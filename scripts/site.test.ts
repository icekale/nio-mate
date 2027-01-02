import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, posix } from "node:path";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { navGroups, pageLabels } from "../apps/web/nav.js";
import { mirror } from "./mirror-release.mjs";

const read = (path: string) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");
const names = ["index.html", "features.html", "cars.html", "updates.html", "docs.html", "ai.html", "install.html", "guide.html", "faq.html", "feedback.html"];
// 中文页在 site/，英文页在 site/en/，文件名相同
const folders = ["", "en/"];
const pages = new Map(folders.flatMap(folder => names.map(name => [folder + name, read(`site/${folder}${name}`)] as const)));
const each = (name: string) => folders.map(folder => [folder, pages.get(folder + name)!] as const);
// 英文界面的译文。菜单里有的词以导航的写法为准，例如「补能‖导航」
const { nioWords: words, nioServerWords: serverWords }: Record<"nioWords" | "nioServerWords", Record<string, string>> = runInNewContext(`window = {}; ${read("apps/web/lang/en.js")}; window`);
const navKeys = [...read("apps/web/nav.js").matchAll(/t`([^`]+)`/g)].map(([, key]) => key);
const inEnglish = (label: string) => words[navKeys.find(key => key.split("‖")[0] === label) ?? label];

test("三套配色用到的图片都在", () => {
  const shots = [...pages.values()].join("").matchAll(/data-shot="([^"]+)"/g);
  const files = new Set([...shots].flatMap(([, name]) => ["nio", "onvo", "firefly"].map(skin => `img/${name.replace("$", skin)}`)));
  assert.ok(files.size > 20);
  for (const file of files) assert.ok(existsSync(new URL(`../site/${file}`, import.meta.url)), file);
  // 没有脚本时看到的是蔚来配色的同一张图
  for (const [name, page] of pages) for (const [, shot, src] of page.matchAll(/data-shot="([^"]+)" (?:src|srcset)="([^"]+)"/g)) {
    assert.equal(src, `${name.startsWith("en/") ? "../" : ""}img/${shot.replace("$", "nio")}`, name);
  }
});

type DeskWords = Record<string, string | string[] | ((...values: string[]) => string)>;
const desk: Record<"zh" | "en", DeskWords> = runInNewContext(`${read("site/desk.js")}\n;deskWords`);

test("首屏的演示桌面：车图都在，提醒的文字和应用发的一样", () => {
  const alerts = read("crates/nio-mated/src/vehicle_alerts.rs");
  const pictures = [...read("site/desk.js").matchAll(/pic: '([^']+)'/g)].map(([, file]) => file);
  assert.equal(pictures.length, 5);
  for (const file of pictures) assert.ok(existsSync(new URL(`../site/img/${file}`, import.meta.url)), file);
  for (const text of [desk.zh.lowAlert, desk.zh.openAlert, desk.zh.openText]) assert.ok(alerts.includes(`"${text}"`), `${text}`);
});

test("首屏的演示桌面：两种语言的字一一对应，英文和应用一样", () => {
  // 主页自己写的，应用里没有这几句
  const own = new Set(["mine", "picture", "hide", "hideNote", "close", "syncedNow", "place", "tripAt", "route"]);
  const samples: Record<string, string[]> = { lowText: ["18", "87"], battery: ["75"], range: ["450 km"], actual: ["364 km"], full: ["14:35"], read: ["ES6", "2 分钟前"], refresh: ["ES6"], refreshing: ["ES6"], switched: ["ES6"], swaps: ["3"] };
  const known = Object.entries({ ...serverWords, ...words });
  const patterns = known.filter(([source]) => /\{\d\}/.test(source) && /[\u4e00-\u9fff]/.test(source)).sort(([a], [b]) => b.replace(/\{\d\}/g, "").length - a.replace(/\{\d\}/g, "").length);
  // 先找整句，再找带值的句子，值也照样翻译
  const translate = (text: string): string => {
    const whole = inEnglish(text) ?? serverWords[text];
    if (whole !== undefined || !/[\u4e00-\u9fff]/.test(text)) return whole ?? text;
    for (const [source, english] of patterns) {
      const match = new RegExp(`^${source.split(/\{\d\}/).map(part => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("(.*?)")}$`).exec(text);
      if (match) return english.replace(/\{(\d)(?:#([^|}]+)\|([^}]+))?\}/g, (_, at, one, many) => one ? (match[+at + 1] === "1" ? one : many) : translate(match[+at + 1]!));
    }
    return `没有译文：${text}`;
  };
  assert.deepEqual(Object.keys(desk.en), Object.keys(desk.zh));
  let checked = 0;
  for (const [key, chinese] of Object.entries(desk.zh)) {
    const english = desk.en[key]!, values = samples[key] ?? ["ES6"];
    const say = (word: typeof chinese, given: string[]) => typeof word === "function" ? [word(...given)] : [word].flat();
    const shown = say(english, values.map(translate));
    for (const text of shown) assert.doesNotMatch(text, /[\u3000-\u9fff\uff00-\uffef]/, key);
    if (own.has(key)) continue;
    assert.deepEqual(shown, say(chinese, values).map(translate), key);
    checked += shown.length;
  }
  assert.ok(checked > 45);
});

test("各页的文件、链接和复制按钮都有对应的内容", () => {
  for (const [name, page] of pages) {
    const links = [...page.matchAll(/(?:src|srcset|href)="([^":]+)"/g)].map(([, link]) => link);
    for (const link of new Set(links)) {
      const [file, id] = link.split("#"), to = file ? posix.join(posix.dirname(name), file) : name;
      assert.ok(existsSync(new URL(`../site/${to}`, import.meta.url)), `${name}: ${link}`);
      if (id) assert.ok(pages.get(to)!.includes(`id="${id}"`), `${name}: ${link}`);
    }
    for (const [, id] of page.matchAll(/data-copy="([^"]+)"/g)) assert.ok(page.includes(`id="${id}"`), `${name}: ${id}`);
  }
});

test("各页的导航和页尾相同，标出当前页", () => {
  const part = (page: string, tag: RegExp) => page.match(tag)![0].replace(/ aria-current="page"/, "").replace(/\n\s*/g, "");
  for (const [folder, home] of each("index.html")) for (const name of names) {
    const page = pages.get(folder + name)!;
    for (const tag of [/<nav class="nav"[\s\S]*?<\/nav>/, /<footer>[\s\S]*?<\/footer>/]) assert.equal(part(page, tag), part(home, tag), folder + name);
    const here = { "guide.html": "docs.html", "ai.html": "docs.html" }[name] ?? name;
    assert.equal(page.match(/<nav class="nav"[\s\S]*? href="([^"]+)" aria-current="page"[\s\S]*?<\/nav>/)?.[1], name === "index.html" ? undefined : here, folder + name);
  }
});

test("中英文的页面、位置和语言链接一一对应", () => {
  for (const folder of folders) assert.deepEqual(readdirSync(new URL(`../site/${folder}`, import.meta.url)).filter(name => name.endsWith(".html")).sort(), [...names].sort(), folder);
  for (const name of names) {
    const [chinese, english] = each(name).map(([, page]) => page), at = `https://niomate.net/`, file = name === "index.html" ? "" : name;
    const ids = (page: string) => [...page.matchAll(/ (?:id|data-copy|data-panel|name)="[^"]+"/g)].map(([id]) => id);
    assert.deepEqual(ids(english), ids(chinese), name);
    assert.match(chinese, /^<!doctype html>\n<html lang="zh-CN">/);
    assert.match(english, /^<!doctype html>\n<html lang="en">/);
    for (const [folder, page] of each(name)) {
      const links = [...page.matchAll(/<link rel="(canonical|alternate)"(?: hreflang="([^"]+)")? href="([^"]+)">/g)].map(([, rel, lang, to]) => `${lang ?? rel} ${to}`);
      assert.deepEqual(links, [`canonical ${at}${folder}${file}`, `zh-CN ${at}${file}`, `en ${at}en/${file}`, `x-default ${at}en/${file}`], folder + name);
    }
    // 换语言只有图标，要换到的语言写给读屏软件
    const link = (page: string) => page.match(/<a class="lang" href="([^"]+)" hreflang="([^"]+)" lang="([^"]+)" aria-label="([^"]+)"><svg viewBox="0 0 16 16" aria-hidden="true"><path d="[^"]+"\/><\/svg><\/a>/)?.slice(1);
    assert.deepEqual(link(chinese), [`en/${name}`, "en", "en", "English"], name);
    assert.deepEqual(link(english), [`../${name}`, "zh-CN", "zh-CN", "中文"], name);
  }
});

// 像浏览器那样运行 site.js，返回换到了哪里；pick 是点语言图标以后记下的选择
function arrive(address: string, { lang = "zh-CN", languages = ["en-US"], zone = "Europe/Berlin", agent = "Chrome", saved = null as string | null | Error } = {}) {
  const { pathname, search, hash } = new URL(address, "https://niomate.net"), link = Object.assign(new EventTarget(), { hreflang: lang === "en" ? "zh-CN" : "en", search: "", hash: "" });
  let to = "", ready = () => {}, pick = "";
  runInNewContext(read("site/site.js"), {
    document: { documentElement: { lang, dataset: {} }, querySelectorAll: (what: string) => what === ".lang" ? [link] : [], getElementById: () => null },
    location: { pathname, search, hash, replace(next: string) { to = new URL(next, `https://niomate.net${pathname}`).href.slice("https://niomate.net".length); } },
    navigator: { languages, userAgent: agent }, Intl: { DateTimeFormat: () => ({ resolvedOptions: () => ({ timeZone: zone }) }) },
    localStorage: { getItem(key: string) { if (saved instanceof Error) throw saved; return key === "lang" ? saved : null; }, setItem(key: string, value: string) { if (key === "lang") pick = value; } },
    addEventListener: (name: string, run: () => void) => { if (name === "DOMContentLoaded") ready = run; },
  });
  ready();
  link.dispatchEvent(new Event("click"));
  return { to, pick, link: link.search + link.hash };
}

test("不是中国用户的浏览器打开中文页，换成同一页的英文", () => {
  assert.equal(arrive("/").to, "/en/");
  assert.equal(arrive("/feedback.html?v=2.14.0#text").to, "/en/feedback.html?v=2.14.0#text");
  for (const languages of [["de-DE", "en"], ["ja"], []]) assert.equal(arrive("/faq.html", { languages }).to, "/en/faq.html");
  // 语言里有中文、时区在中国的，都算中国用户
  for (const languages of [["zh-CN"], ["zh-TW", "en"], ["en-US", "zh-Hans-CN"], ["ZH"]]) assert.equal(arrive("/", { languages }).to, "", languages.join());
  for (const zone of ["Asia/Shanghai", "Asia/Urumqi"]) assert.equal(arrive("/", { zone }).to, "", zone);
  // 自己换回中文的、读不了记录的、搜索引擎，都不换；英文页从来不换
  assert.equal(arrive("/", { saved: "zh-CN" }).to, "");
  assert.equal(arrive("/", { saved: "en" }).to, "/en/");
  assert.equal(arrive("/", { saved: new Error("blocked") }).to, "");
  for (const agent of ["Mozilla/5.0 (compatible; Googlebot/2.1)", "Mozilla/5.0 (compatible; Baiduspider/2.0)", "bingbot/2.0"]) assert.equal(arrive("/", { agent }).to, "", agent);
  for (const languages of [["en-US"], ["zh-CN"]]) assert.equal(arrive("/en/faq.html", { lang: "en", languages }).to, "");
});

test("点语言图标停在同一处，并记住选了哪种", () => {
  assert.deepEqual(arrive("/en/feedback.html?v=2.14.0#text", { lang: "en" }), { to: "", pick: "zh-CN", link: "?v=2.14.0#text" });
  assert.equal(arrive("/faq.html", { languages: ["zh-CN"] }).pick, "en");
});

test("英文页里没有漏译的中文", () => {
  for (const name of names) {
    const page = pages.get(`en/${name}`)!.replace(/<a class="lang"[^>]*>/, "").replace(/<!--[\s\S]*?-->|<style>[\s\S]*?<\/style>/g, "");
    // 类型和安装方式按中文提交，这几个值不显示出来
    const shown = page.replace(/<script>[\s\S]*?<\/script>/g, "").replace(/(name="(?:app|type)" value=)"[^"]+"/g, "$1");
    assert.doesNotMatch(shown, /[\u3000-\u303f\u3400-\u9fff\uff00-\uffef]/, name);
    for (const [, script] of page.matchAll(/<script>([\s\S]*?)<\/script>/g)) assert.doesNotMatch(script.replace(/\/\/ .*$/gm, "").replace(/way = \{[^}]+\}/, ""), /[\u3000-\u9fff]/, name);
  }
});

test("有英文截图的，英文页就用英文的", () => {
  const has = (file: string) => existsSync(new URL(`../site/img/en/${file}`, import.meta.url));
  for (const name of names) {
    const page = pages.get(`en/${name}`)!;
    for (const [, shot] of page.matchAll(/data-shot="([^"]+)"/g)) assert.equal(shot.startsWith("en/"), ["nio", "onvo", "firefly"].every(skin => has(shot.replace("en/", "").replace("$", skin))), `${name}: ${shot}`);
    // 宣传片封面和没有脚本时的首屏截图不分配色
    for (const [, file] of page.replace(/data-shot="[^"]+" (?:src|srcset)="[^"]+"/g, "").matchAll(/(?:src|srcset)="\.\.\/img\/([^"/]+)"/g)) assert.ok(!has(file), `${name}: ${file}`);
  }
});

test("以前发出去的主页链接转到现在的页面", () => {
  for (const [folder, page] of each("index.html")) {
    const script = page.match(/<script>([\s\S]*?)<\/script>/)![1];
    const open = (hash: string) => { let to = ""; runInNewContext(script, { location: { hash, replace(next: string) { to = next; } } }); return to; };
    // 拆页以前主页上的全部位置，首屏、宣传片、隐私和配色还在主页
    for (const id of ["record", "trip", "trip-speed", "cost", "cost-swaps", "mac-look", "mac-look-calm", "android", "android-app", "also", "skins", "brands", "install", "ai", "docker", "updates", "faq"]) {
      const [file, at] = open(`#${id}`).split("#");
      assert.ok(pages.has(folder + file) && file !== "index.html", id);
      if (at) assert.ok(pages.get(folder + file)!.includes(`id="${at}"`), id);
    }
    for (const id of ["", "#film", "#private", "#onvo", "#firefly"]) assert.equal(open(id), "");
  }
});

test("更新页每个版本都链接到自己的发布页", () => {
  const [chinese, english] = each("updates.html").map(([, page]) => [...page.matchAll(/<h3>(v[\d.]+)<small>.*?<\/h3>(.*?)<ul>(.*?)<\/ul>/g)]);
  assert.ok(chinese.length > 5);
  for (const [, version, link] of [...chinese, ...english]) assert.ok(link.includes(`href="https://github.com/icekale/nio-mate/releases/tag/${version}"`), version);
  // 两种语言的版本和条数相同
  const shape = (versions: string[][]) => versions.map(([, version, , list]) => `${version} ${list.split("<li>").length - 1}`);
  assert.deepEqual(shape(english), shape(chinese));
});

test("更新页每个版本都写明发布时刻，顶上的公路按它画天色", () => {
  const pages = each("updates.html"), months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const [chinese, english] = pages.map(([, page]) => [...page.matchAll(/<h3>v[\d.]+<small><time datetime="(\d{4})-(\d\d)-(\d\d)T(\d\d:\d\d)\+08:00">([^<]+)<\/time><\/small><\/h3>/g)].map(([, year, month, day, clock, shown]) => ({ at: `${year}-${month}-${day}T${clock}`, shown, zh: `${year} 年 ${+month} 月 ${+day} 日 ${clock}`, en: `${+day} ${months[+month - 1]} ${year}, ${clock}` })));
  for (const [[name, page], versions] of [[pages[0], chinese], [pages[1], english]] as const) {
    assert.equal(versions.length, page.split("<h3>").length - 1, `${name} 有版本没写时刻`);
    assert.match(page, /<\/ol>\n<script>drive\.start\(\)<\/script>/);
  }
  for (const { shown, zh } of chinese) assert.equal(shown, zh);
  for (const { shown, en } of english) assert.equal(shown, en);
  const order = chinese.map(({ at }) => at);
  assert.deepEqual(english.map(({ at }) => at), order);
  assert.deepEqual([...order].sort().reverse(), order, "新版本在上面");
});

test("更新页的公路：一天里每个时刻都有天色，月亮和当天的月相一致，两种语言的字对应", () => {
  type Words = Record<string, string | ((...values: number[]) => string) | Record<string, string>>;
  type Drive = { say: Words; eggs: Record<string, (page: object) => { name: string; words: Words; gauge: string }>; palette: (skin: string, hour: number) => number[][]; moonAt: (time: number) => number; paperSize: (phone: boolean, screen: { width: number; height: number }, ratio: number) => { w: number; h: number; ratio: number } };
  const load = (english: boolean): Drive => runInNewContext(`${["drive", "egg-nio", "egg-onvo", "egg-firefly"].map(name => read(`site/${name}.js`)).join("\n")}\n;drive`, { root: { classList: { add() {} }, addEventListener() {} }, english, addEventListener() {}, document: { createElement: blank } });
  // 画布在这里画不出来，只看字
  const blank = (): object => ({ addEventListener() {}, setAttribute() {}, getContext: () => ({ createRadialGradient: () => ({ addColorStop() {} }), fillRect() {} }) });
  const { palette, moonAt, paperSize, say: chinese } = load(false), { say: english } = load(true);
  for (const skin of ["nio", "onvo", "firefly"]) for (let hour = 0; hour < 24; hour += .25) {
    const colors = palette(skin, hour);
    assert.ok(colors.length === 11 && colors.flat().every(Number.isFinite), `${skin} ${hour}`);
  }
  // 2026 年 12 月 24 日满月，31 日凌晨下弦，2027 年 1 月 8 日新月
  for (const [day, phase] of [["2026-12-24T09:28+08:00", .5], ["2026-12-31T02:59+08:00", .75], ["2027-01-08T04:24+08:00", 0], ["2027-01-22T20:17+08:00", .5]] as const) assert.ok(Math.abs(moonAt(Date.parse(day)) - phase) < .03, day);
  // 壁纸和屏幕一样的比例，至少 4K，手机的总是竖的。在电脑上领手机的，用常见的手机比例
  const pixels = (...given: Parameters<typeof paperSize>) => { const { w, h, ratio } = paperSize(...given); return [w * ratio, h * ratio].map(Math.round).join("x"); };
  assert.equal(pixels(false, { width: 1512, height: 982 }, 2), "3840x2494");
  assert.equal(pixels(true, { width: 1512, height: 982 }, 2), "2160x4693");
  assert.equal(pixels(true, { width: 393, height: 852 }, 3), "2160x4683");
  assert.equal(pixels(true, { width: 852, height: 393 }, 3), "2160x4683");
  assert.equal(pixels(false, { width: 2560, height: 1440 }, 2), "5120x2880");
  assert.equal(pixels(false, { width: 820, height: 1180 }, 2), "2668x3840");
  const same = (english: Words, chinese: Words) => {
    assert.deepEqual(Object.keys(english).sort(), Object.keys(chinese).sort());
    for (const [key, word] of Object.entries(english)) assert.doesNotMatch(typeof word === "function" ? word(2027, 0, 1) : typeof word === "string" ? word : Object.values(word).join(), /[\u3000-\u9fff\uff00-\uffef]/, key);
  };
  same(english, chinese);
  // 三个彩蛋各有自己的字、按钮和计数的名字，名字要和接收函数里的一样
  const ready = (drive: Drive) => Object.entries(drive.eggs).map(([skin, make]) => [skin, make({ items: [], dash: {}, still: {}, ended() {} })] as const);
  const [here, there] = [load(false), load(true)].map(ready);
  assert.deepEqual(here.map(([skin]) => skin), ["nio", "onvo", "firefly"]);
  here.forEach(([, egg], i) => same(there[i]![1].words, egg.words));
  for (const word of ["go", "back"]) assert.deepEqual(Object.keys(chinese[word]!), here.map(([skin]) => skin));
  assert.ok(read("deploy/edgeone/feedback.js").includes(`const EGGS = [${["fireflies", "swaps", "packs"].map(name => `'${name}'`).join(", ")}]`));
  assert.deepEqual(here.map(([, egg]) => egg.name).sort(), ["fireflies", "packs", "swaps"]);
});

test("宣传片点了才下载，可以边下边播", () => {
  const [films, same] = each("index.html").map(([folder, page]) => {
    assert.doesNotMatch(page, /<video|autoplay|preload/);
    return page.match(/<a class="film" href="([^"]+)" data-film data-tall="([^"]+)"><picture>.*? loading="lazy"/)!.slice(1).map(film => posix.join(folder, film));
  });
  assert.deepEqual(same, films);
  // 索引在最前面，浏览器不用下载完就能开始播放
  for (const name of films) {
    const film = readFileSync(new URL(`../site/${name}`, import.meta.url));
    assert.equal(film.toString("latin1", 4 + film.readUInt32BE(0), 8 + film.readUInt32BE(0)), "moov", name);
  }
});

test("主页的行程没有脚本时也能看，读数和数据一致", () => {
  for (const [, page] of each("index.html")) {
    const points: number[][] = JSON.parse(page.match(/data-points='([^']+)'/)![1]);
    assert.equal(points.length, 40);
    for (let i = 1; i < points.length; i++) assert.ok(points[i][3] > points[i - 1][3] && points[i][4] <= points[i - 1][4], `${i}`);
    const input = page.match(/<input type="range" min="0" max="39" value="(\d+)"[^>]* hidden>/)!;
    const [x, y, speed, km, soc] = points[Number(input[1])];
    assert.ok(page.includes(`class="here" cx="${x}" cy="${y}"`));
    const shown = (name: string) => page.match(new RegExp(`data-now="${name}">([^<]+)<`))![1];
    assert.deepEqual([shown("speed"), shown("km"), shown("soc")], [String(speed), km.toFixed(1), soc.toFixed(1)]);
  }
});

test("发布时共用文件的名字带内容版本，旧页面要的旧文件也还在", () => {
  const dir = mkdtempSync(join(tmpdir(), "nio-site-")), git = (...args: string[]) => execFileSync("git", ["-c", "user.name=test", "-c", "user.email=test@example.com", ...args], { cwd: dir });
  // 提交一版再发布，返回每页用到的共用文件和它们的内容
  const release = (out: string) => {
    git("add", "-A", "site");
    git("commit", "-qm", out, "--allow-empty");
    cpSync(join(dir, "site"), join(dir, out), { recursive: true });
    execFileSync(process.execPath, [new URL("stamp-site.mjs", import.meta.url).pathname, out], { cwd: dir });
    return [...pages.keys()].map(name => [...readFileSync(join(dir, out, name), "utf8").matchAll(/="((?:\.\.\/)?(?:site|desk|drive|egg-\w+)\.[^"]+)"/g)].map(([, file]) => posix.join(posix.dirname(name), file!)));
  };
  const content = (out: string, file: string) => readFileSync(join(dir, out, file), "utf8");
  try {
    cpSync(new URL("../site", import.meta.url), join(dir, "site"), { recursive: true, filter: file => !/\.(mp4|webp)$/.test(file) });
    git("init", "-q");
    const first = release("first");
    // 首屏桌面的两个文件只有主页有，公路的两个和三个彩蛋只有更新页有，中英文页用的是同一份
    [...pages.keys()].forEach((name, i) => {
      const more = name.endsWith("index.html") ? "desk" : name.endsWith("updates.html") ? "drive" : "", css = more && ` ${more}\\.\\w{8}\\.css`;
      assert.match(first[i]!.join(" "), new RegExp(`^site\\.\\w{8}\\.css${css} site\\.\\w{8}\\.js${css.replace(/css$/, "js")}${more === "drive" ? " egg-nio\\.\\w{8}\\.js egg-onvo\\.\\w{8}\\.js egg-firefly\\.\\w{8}\\.js" : ""}$`), name);
    });
    const used = [...new Set(first.flat())];
    assert.equal(used.length, 9);
    assert.deepEqual(release("same"), first, "内容不变，名字就不变");

    appendFileSync(join(dir, "site/site.css"), ".nav { display: contents; }\n");
    appendFileSync(join(dir, "site/font/heading.woff2"), "x");
    const second = release("second");
    assert.notEqual(second[0]![0], first[0]![0]);
    for (const file of used) assert.equal(content("second", file), content("first", file), file);
    for (const [out, [css]] of [["first", first[0]!], ["second", second[0]!]] as const) {
      const face = content(out, css!).match(/url\("(font\/heading\.\w{8}\.woff2)"\)/)![1]!;
      assert.equal(content("second", face), content(out, face));
    }
  } finally { rmSync(dir, { recursive: true }); }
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
  for (const folder of folders) {
    const shown = names.flatMap(name => commands(pages.get(folder + name)!));
    assert.equal(shown.length, 3);
    for (const command of shown) assert.equal(command, expected);
    const compose = pages.get(`${folder}install.html`)!.match(/id="compose"[^>]*>([\s\S]*?)<\/pre>/)![1];
    for (const part of ["/tmp:rw,nosuid,nodev,mode=1777,size=64m", "no-new-privileges:true", "nio-mate-data:/data", "nio-mate-keys:/keys", "ghcr.io/icekale/nio-mate:latest"]) {
      assert.ok(expected.includes(part) && compose.includes(part), part);
    }
  }
  // 其他命令两种语言逐字相同
  const code = (page: string) => [...page.matchAll(/<pre id="(?!compose|cmd-lan)[^>]*tabindex="0"[^>]*>([\s\S]*?)<\/pre>/g)].map(([, text]) => text);
  for (const name of names) assert.deepEqual(code(pages.get(`en/${name}`)!), code(pages.get(name)!), name);
});

test("各页发给 AI 的话相同，里面的网址打得开", () => {
  for (const folder of folders) {
    const asks = names.flatMap(name => [...pages.get(folder + name)!.matchAll(/id="ai-prompt">([^<]+)</g)].map(([, ask]) => ask));
    assert.equal(asks.length, 3);
    assert.equal(new Set(asks).size, 1);
    assert.equal(asks[0].match(/https:\/\/niomate\.net\/(\S+)/)![1], `${folder}ai.html`);
  }
});

test("写出来的网址和 README 的位置都在，英文页用英文的那一份", () => {
  const slug = (title: string) => title.toLowerCase().replace(/[^\p{L}\p{N}\s-]/gu, "").trim().replace(/\s/g, "-");
  const headings = (file: string) => new Set([...read(file).matchAll(/^#+ (.+)$/gm)].map(([, title]) => slug(title)));
  for (const [name, page] of pages) {
    const english = name.startsWith("en/"), body = page.replace(/<head>[\s\S]*?<\/head>|<form id="form"[^>]*>/g, "");
    // download/ 发布时才有，由「发布时把安装包和版本信息放进 download/」核对
    for (const [, path, id] of body.matchAll(/https:\/\/niomate\.net\/(?!download\/)([\w/.]*)(?:#([\w-]+))?/g)) {
      assert.equal(path.startsWith("en/"), english, `${name}: ${path}`);
      assert.ok(pages.get(path)!.includes(id ? `id="${id}"` : "<main"), `${name}: ${path}#${id}`);
    }
    for (const [, file = "README.md", id] of body.matchAll(/https:\/\/(?:github\.com\/icekale\/nio-mate(?:\/blob\/main\/)?|raw\.githubusercontent\.com\/icekale\/nio-mate\/main\/)([\w/.-]+\.md)?(?:#([^"]+))?"/g)) {
      if (id) assert.ok(headings(file).has(id), `${name}: ${file}#${id}`);
      else assert.ok(existsSync(new URL(`../${file}`, import.meta.url)), `${name}: ${file}`);
      if (english && /README|configuration/.test(file) && (id || file !== "README.md")) assert.match(file, /\.en\.md$/, name);
    }
  }
});

test("应用里打开主页的链接都打得开，英文界面用英文页", () => {
  const links = (file: string) => [...read(file).matchAll(/https:\/\/niomate\.net\/([\w/.-]+\.html)(?:#([\w-]+))?/g)];
  const android = (folder: string) => links(`apps/android/src/main/res/${folder}/strings.xml`);
  const chinese = [...links("apps/web/index.html"), ...links("src/Desktop.tsx"), ...android("values-zh")];
  const english = [...chinese.slice(0, 2).map(([url]) => words[url]!.match(/niomate\.net\/([\w/.-]+)()/)!), ...android("values")];
  assert.equal(chinese.length, 3);
  assert.deepEqual(english.map(([, path]) => path), chinese.map(([, path]) => `en/${path}`));
  for (const [, path, id] of [...chinese, ...english]) assert.ok(pages.get(path!)?.includes(id ? `id="${id}"` : "<main"), `${path}#${id}`);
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

test("英文页里的入口和界面上的字，与英文界面一致", () => {
  const english = (path: string) => path.split(" → ").map(step => step.split("、").map(label => inEnglish(label) ?? label).join(", ")).join(" → ");
  const paths = (page: string) => [...page.matchAll(/class="path">([^<]+)</g)].map(([, path]) => path);
  const [chinese, shown] = each("guide.html").map(([, page]) => paths(page));
  assert.equal(shown.length, chinese.length);
  chinese.forEach((path, i) => { if (path.includes(" → ")) assert.equal(shown[i], english(path)); });
  // 正文里用「」引的菜单和按钮，界面上有这个词的，英文页要写一样的
  let found = 0;
  for (const name of ["docs.html", "ai.html", "install.html", "guide.html", "faq.html"]) {
    for (const [, label] of pages.get(name)!.matchAll(/「([^」]+)」/g)) {
      const word = label.split(" → ").every(inEnglish) ? english(label) : undefined;
      if (word) { found++; assert.ok(pages.get(`en/${name}`)!.includes(word), `${name}: ${label} → ${word}`); }
    }
  }
  assert.ok(found > 20);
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
  assert.match(issue.body.body, /- 类型：没有填\n- 安装方式：Mac 版\n- 版本号：没有填\n- 品牌车型：没有填\n- 联系方式：微信 \\- 假的一行$/);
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

test("看完彩蛋的人一位一位往上数，同时到的不会重号，三个彩蛋分开数", async () => {
  const load = (start: object, name = "fireflies") => {
    let run!: (event: object) => void, file = JSON.stringify(start), version = 1, rush = 0;
    runInNewContext(read("deploy/edgeone/feedback.js"), {
      Response, atob, btoa, console: { error() {} }, env: { githubToken: "test-token" },
      addEventListener: (_: string, listen: typeof run) => { run = listen; },
      async fetch(url: string, { method, body }: { method: string; body?: string }) {
        if (method === "GET") { assert.ok(url.endsWith(`/contents/${name}.json?ref=count`), url); return Response.json({ sha: String(version), content: btoa(file).replace(/.{8}/g, "$&\n") }); }
        const sent = JSON.parse(body!); assert.equal(sent.branch, "count");
        // 读完以后有别人先写了
        if (rush-- > 0) { file = JSON.stringify({ ...JSON.parse(file), total: JSON.parse(file).total + 1 }); version++; }
        if (sent.sha !== String(version)) return new Response("{}", { status: 409 });
        file = atob(sent.content); version++; return Response.json({});
      },
    });
    return async ({ origin = "https://niomate.net", method = "POST", others = 0, of = name === "fireflies" ? "" : `?of=${name}` } = {}) => {
      rush = others;
      const response: Response = await new Promise(done => run({ request: new Request(`https://niomate.net/api/fireflies${of}`, { method, headers: { origin } }), respondWith: done }));
      return [response.status, (await response.json() as { total?: number }).total];
    };
  };
  const arrive = load({ total: 0 });
  assert.deepEqual([await arrive(), await arrive(), await arrive({ others: 2 })], [[200, 1], [200, 2], [200, 5]]);
  assert.deepEqual([await arrive({ origin: "https://a.test" }), await arrive({ method: "GET" }), await arrive({ others: 9 }), await arrive()], [[403, undefined], [403, undefined], [502, undefined], [200, 11]]);
  const hour = Math.floor(Date.now() / 3600e3);
  assert.deepEqual([await load({ total: 900, hour, recent: 200 })(), await load({ total: 900, hour: hour - 1, recent: 200 })()], [[429, undefined], [200, 901]]);
  for (const name of ["swaps", "packs"]) { const arrive = load({ total: 7 }, name); assert.deepEqual([await arrive(), await arrive({ of: "?of=x/../fireflies" }), await arrive({ of: "?of=" })], [[200, 8], [403, undefined], [403, undefined]]); }
  for (const path of ["feedback", "fireflies", "fireflies?of=swaps", "fireflies?of=packs"]) assert.ok(read("deploy/edgeone/README.md").includes(`/api/${path}`));
  assert.ok(read("site/drive.js").includes("fetch(`https://niomate.net/api/fireflies${name === 'fireflies' ? '' : `?of=${name}`}`, { method: 'POST' })"));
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
  const receiver = read("deploy/edgeone/feedback.js");
  for (const [, page] of each("feedback.html")) {
    assert.match(page, /<form id="form" action="https:\/\/niomate\.net\/api\/feedback" hidden>/);
    const fields = new Set([...page.matchAll(/<(?:input|textarea)[^>]* name="([^"]+)"/g)].map(([, name]) => name));
    for (const name of fields) assert.ok(receiver.includes(`'${name}'`), name);
    assert.equal(fields.size, 7);
    // 每一种类型都有自己的标题和提示
    const types = [...page.matchAll(/name="type" value="([^"]+)"/g)].map(([, value]) => value);
    assert.equal([...page.match(/const kinds = \[(.+)\];/)![1]!.matchAll(/\['/g)].length, types.length);
  }
  for (const origin of ["https://niomate.net", "http://niomate.net"]) assert.equal((await submit({ text: "问题" }, { origin })).allow, origin);
  assert.equal((await submit({ text: "问题" }, { origin: "https://a.test" })).allow, null);
});

test("从应用打开反馈页时，带来的安装方式都能选上", () => {
  const values = each("feedback.html").map(([, page]) => {
    const ways = [...page.match(/way = \{([^}]+)\}/)![1]!.matchAll(/(\w+): '([^']+)'/g)];
    assert.deepEqual(ways.map(([, id]) => id), ["mac", "docker", "android"]);
    for (const [, id, label] of ways) assert.ok(page.includes(`name="app" value="${label}"`), id);
    return [...page.matchAll(/name="app" value="([^"]+)"/g)].map(([, value]) => value);
  });
  // 维护者看到的安装方式，两种语言写成一样的
  assert.deepEqual(values[1], values[0]);
});

test("反馈页的提示里有应用认识的每种车型，版本从更新页读", () => {
  const models = [...read("apps/web/garage.js").match(/const models = new Set\(\[([^\]]+)\]/)![1].matchAll(/'([^']+)'/g)].map(([, model]) => model);
  assert.ok(models.length > 10);
  const [chinese, english] = each("feedback.html").map(([, page]) => [...page.matchAll(/<option value="([^"]+)"/g)].map(([, value]) => value.split(" ").at(-1)!.replace("萤火虫", "Firefly")));
  assert.deepEqual(english, chinese);
  for (const model of models) assert.ok(chinese.includes(model), model);
  // 反馈页取 .log h3 开头的文字
  for (const [folder, page] of each("updates.html")) assert.match(page, /<ol class="log">\s*<li><div><h3>v[\d.]+<small>/, folder);
});

test("英文反馈页不显示接收函数的中文说明", () => {
  const page = pages.get("en/feedback.html")!, known = page.match(/reasons = \{([^}]+)\}/)![1];
  const sent = new Set([...read("deploy/edgeone/feedback.js").matchAll(/answer\((\d+), \{ error: '[^']/g)].map(([, status]) => status));
  assert.deepEqual([...known.matchAll(/(\d+): '/g)].map(([, status]) => status), [...sent].sort());
  assert.doesNotMatch(page, /reply\.error/);
});

test("换配色时，英文页用上一级的图片", () => {
  for (const [lang, folder] of [["zh-CN", "img/"], ["en", "../img/"]]) {
    const picture = { tagName: "IMG", dataset: { shot: "$-web.webp" }, src: "" };
    runInNewContext(read("site/site.js"), {
      document: { documentElement: { lang, dataset: {} }, querySelectorAll: (what: string) => what === "[data-shot]" ? [picture] : [] },
      location: { hash: "#onvo" }, localStorage: { getItem() {}, setItem() {} }, addEventListener() {},
    });
    assert.equal(picture.src, `${folder}onvo-web.webp`);
  }
});

test("发布时把安装包和版本信息放进 download/，校验值不对就停下", async () => {
  const site = mkdtempSync(join(tmpdir(), "nio-mirror-")), github = "https://github.com/icekale/nio-mate/releases/download";
  const files = new Map<string, string>();
  const release = (version: string, more = {}) => ({
    tag_name: `v${version}`, published_at: "2027-01-01T00:00:00Z", body: "## 更新内容", draft: false, prerelease: false, ...more,
    assets: [`NIO-Mate-${version}-arm64.dmg`, `NIO-Mate-${version}-intel.dmg`, `NIO-Mate-${version}-android.apk`, `nio-mate-${version}-docker-arm64.tar.gz`, "SHA256SUMS.txt"].map(name => {
      const url = `${github}/v${version}/${name}`, content = `${version} ${name}`;
      files.set(url, content);
      return { name, size: content.length, digest: `sha256:${createHash("sha256").update(content).digest("hex")}`, browser_download_url: url };
    }),
  });
  // GitHub 的列表按时间排，最新的正式版不一定在最前面
  const latest = release("2.16.0"), list = [release("2.17.0", { draft: true }), release("2.7.7"), latest, release("2.15.0"), release("2.14.0")];
  const read = async (url: string) => Buffer.from(url.endsWith("/latest") ? JSON.stringify(latest) : url.includes("?per_page=") ? JSON.stringify(list) : files.get(url)!);
  try {
    assert.equal(await mirror(site, read), "v2.16.0");
    const kept = readdirSync(join(site, "download"));
    assert.deepEqual(kept.filter(name => name.endsWith(".apk")).sort(), ["NIO-Mate-2.15.0-android.apk", "NIO-Mate-2.16.0-android.apk", "NIO-Mate-2.7.7-android.apk", "NIO-Mate-android.apk"]);
    assert.ok(!kept.some(name => /docker|SUMS|2\.17/.test(name)));
    const copy = JSON.parse(readFileSync(join(site, "download/latest.json"), "utf8"));
    assert.equal(copy.tag_name, "v2.16.0");
    for (const asset of copy.assets) {
      const name = asset.browser_download_url.replace("https://niomate.net/download/", "");
      assert.equal(asset.digest, `sha256:${createHash("sha256").update(readFileSync(join(site, "download", name))).digest("hex")}`);
    }
    // 安装页的链接不带版本，要和放上去的文件对得上
    for (const [folder, page] of each("install.html")) {
      const links = [...page.matchAll(/https:\/\/niomate\.net\/download\/([^"]+)/g)].map(([, name]) => name!);
      assert.deepEqual(links.sort(), ["NIO-Mate-android.apk", "NIO-Mate-arm64.dmg", "NIO-Mate-intel.dmg"], folder);
      for (const name of links) assert.ok(kept.includes(name), name);
    }
    files.set(`${github}/v2.16.0/NIO-Mate-2.16.0-android.apk`, "被换掉了");
    await assert.rejects(mirror(site, read), /校验值不同/);
  } finally { rmSync(site, { recursive: true }); }
});
