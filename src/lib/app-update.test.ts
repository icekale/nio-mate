import assert from "node:assert/strict";
import test from "node:test";
import { releaseNotes } from "./app-update";

test("只列出更新条目，不带安装方法和 Markdown 记号", () => {
  const notes = "## 安装\n\n- 下载 DMG\n\n## 更新内容\n\n- **轨迹地图**：把行程画在 `一张图` 上，见 [说明](https://example.com)。\n- 修复若干问题\n";
  assert.deepEqual(releaseNotes(notes), [
    { title: "轨迹地图", text: "把行程画在 一张图 上，见 说明。" },
    { title: "", text: "修复若干问题" },
  ]);
});

test("英文界面列出英文的更新条目，旧的发布说明没有英文时照列中文", () => {
  const chinese = "## 安装\n\n- 下载 DMG\n\n## 更新内容\n\n- **轨迹地图**：把行程画在一张图上。\n";
  const both = `<details>\n<summary>English</summary>\n\n## Install\n\n- Download the DMG\n\n## What's new\n\n- **Trip map**: shows all trips on one map.\n\n</details>\n\n${chinese}`;
  const inChinese = [{ title: "轨迹地图", text: "把行程画在一张图上。" }];
  assert.deepEqual(releaseNotes(both, true), [{ title: "Trip map", text: "shows all trips on one map." }]);
  assert.deepEqual(releaseNotes(both, false), inChinese);
  assert.deepEqual(releaseNotes(chinese, true), inChinese);
});
