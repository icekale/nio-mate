import assert from "node:assert/strict";
import test from "node:test";
import { groupOf, navGroups, navGroupsFor, pageAllowed, pageFromHash, pageLabels } from "../apps/web/nav.js";

test("每个页面只归到一个分组，归类前的链接仍能打开", () => {
  assert.deepEqual(navGroups.flatMap(group => group.pages).sort(), Object.keys(pageLabels).sort());

  const before = ["home", "energy", "drives", "updates", "geofences", "settings", "details", "trips", "timeline", "places",
    "journeys", "stats", "battery", "achievements", "trends", "orders", "checkin", "tasks", "sync"];
  for (const page of before) assert.equal(pageFromHash("#" + page), page);
  assert.equal(pageFromHash("#states"), "timeline");
  assert.equal(groupOf(pageFromHash("#states")).label, "行程");
  assert.equal(pageFromHash(""), "home");
  assert.equal(pageFromHash("#unknown"), "home");
});

test("乐道账号隐藏签到、福利任务和库存提醒", () => {
  const pages = navGroupsFor("onvo").flatMap(group => group.pages);
  for (const page of ["checkin", "tasks", "stock"]) assert.equal(pages.includes(page as never), false, page);
  assert.equal(pageAllowed("checkin", "onvo"), false);
  assert.equal(pageAllowed("home", "onvo"), true);
  assert.deepEqual(navGroupsFor("nio"), navGroups);
  assert.equal(pageAllowed("checkin", "nio"), true);
});
