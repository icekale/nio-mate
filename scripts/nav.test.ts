import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import type { Level } from "../apps/web/access.js";
import { everyCarPages, feedbackUrl, groupOf, navGroups, navGroupsFor, pageAllowed, pageFromHash, pageLabels, partFromHash } from "../apps/web/nav.js";

test("每个页面只归到一个分组，归类前的链接仍能打开", () => {
  assert.deepEqual(navGroups.flatMap(group => group.pages).sort(), Object.keys(pageLabels).sort());

  const before = ["home", "energy", "drives", "updates", "geofences", "settings", "trips", "timeline", "places",
    "journeys", "stats", "battery", "achievements", "trends", "orders", "checkin", "tasks", "sync"];
  for (const page of before) assert.equal(pageFromHash("#" + page), page);
  assert.equal(pageFromHash("#states"), "timeline");
  assert.equal(groupOf(pageFromHash("#states")).label, "行程");
  assert.equal(pageFromHash("#details"), "home", "车辆详情并入了概览");
  assert.equal(pageFromHash("#visitors"), "account", "家庭成员并入了我的账号");
  assert.equal(pageFromHash(""), "home");
  assert.equal(pageFromHash("#unknown"), "home");
});

test("「同步与设置」的每一项有自己的地址，别的页面没有", () => {
  assert.equal(pageFromHash("#sync/alerts"), "sync");
  assert.equal(partFromHash("#sync/alerts"), "alerts");
  for (const hash of ["#sync", "#sync/", "#drives/alerts", "", "#unknown/alerts"]) assert.equal(partFromHash(hash), "", hash);
});

test("没有蔚来账号时隐藏签到、福利任务和库存提醒", () => {
  const pages = navGroupsFor({ rewards: false }).flatMap(group => group.pages);
  for (const page of ["checkin", "tasks", "stock"]) assert.equal(pages.includes(page as never), false, page);
  assert.deepEqual(navGroupsFor().flatMap(group => group.pages), navGroups.flatMap(group => group.pages).filter(page => page !== "companion"));
});

test("只有乐道账号时能看福利任务，没有签到和库存提醒", () => {
  const rewards = navGroupsFor({ rewards: false, tasks: true }).find(group => group.id === "rewards");
  assert.deepEqual(rewards?.pages, ["tasks"]);
});

test("看老伙伴时只有以前的记录，没有要看现在情况的页面", () => {
  const pages = navGroupsFor({ companion: true }).flatMap(group => group.pages);
  assert.equal(pages[0], "companion");
  for (const page of ["drives", "trips", "timeline", "journeys", "orders", "swaps", "stats", "achievements"] as const) assert.ok(pages.includes(page), page);
  for (const page of ["home", "dispatch", "stations", "checkin", "tasks", "sync", "settings", "account"] as const) assert.equal(pages.includes(page), false, page);
  assert.equal(pageAllowed("companion"), false, "现在的车没有这个页面");
});

test("能把所有车合在一起看的页面都要能看全部记录的权限", () => {
  for (const page of everyCarPages) {
    assert.ok(Object.hasOwn(pageLabels, page), page);
    assert.equal(pageAllowed(page, { level: "status" }), false, page);
  }
});

test("每一级家庭成员只看到自己能打开的页面", () => {
  const pagesOf = (level: Level) => navGroupsFor({ level }).flatMap(group => group.pages);
  assert.deepEqual(pagesOf("status"), ["home", "updates", "checkin", "tasks", "sync", "account"]);
  const all = pagesOf("all");
  assert.ok(all.includes("trips") && all.includes("stats") && !all.includes("settings"));
  assert.ok(pagesOf("operate").includes("settings"));
  for (const page of ["app", "stock"] as const) assert.equal(pagesOf("operate").includes(page), false, page);
  // 每个人都能看自己的身份、退出看板；连接服务器的 Mac 还要能更新自己
  assert.ok(pageAllowed("account", { level: "status" }));
  assert.ok(pageAllowed("app", { level: "status", desktop: true }));
});

test("「反馈问题」带上安装方式和版本号，主页的反馈页认得", () => {
  const page = readFileSync(new URL("../site/feedback.html", import.meta.url), "utf8");
  for (const app of ["mac", "docker", "android"] as const) {
    const url = new URL(feedbackUrl(app, "2.12.1"));
    assert.equal(url.origin + url.pathname, "https://niomate.net/feedback.html");
    assert.deepEqual([...url.searchParams], [["app", app], ["version", "2.12.1"]]);
    assert.match(page, new RegExp(`\\b${app}: '`), app);
  }
  for (const key of ["app", "version"]) assert.ok(page.includes(`from.get('${key}')`), key);
});
