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
