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

test("乐道和萤火虫账号隐藏签到、福利任务和库存提醒", () => {
  for (const brand of ["onvo", "firefly"]) {
    const pages = navGroupsFor(brand).flatMap(group => group.pages);
    for (const page of ["checkin", "tasks", "stock"]) assert.equal(pages.includes(page as never), false, `${brand} ${page}`);
    assert.equal(pageAllowed("checkin", brand), false);
    assert.equal(pageAllowed("home", brand), true);
  }
  assert.deepEqual(navGroupsFor("nio"), navGroups);
  assert.equal(pageAllowed("checkin", "nio"), true);
});
