import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import vm from "node:vm";

/** 像壳层那样把脚本注入页面；计时器不提供，页面定时去问就会报错 */
function page(shim: string) {
  const window: Record<string, any> = { __TAURI_INTERNALS__: { invoke: async () => null }, fetch: async () => null };
  vm.runInNewContext(readFileSync(new URL(`../src-tauri/src/${shim}`, import.meta.url), "utf8"), { window, console, location: { search: "" } });
  return window;
}
/** 壳层在 state.rs 里调用的函数，名字要和页面里的一致 */
const calls = readFileSync(new URL("../src-tauri/src/state.rs", import.meta.url), "utf8").match(/window\.nio\w+(?=\()/g)!;

test("有新读数或点了菜单，应用一通知，窗口就更新", () => {
  const seen: string[] = [];
  const main = page("shim_account.js");
  main.nioAccount.onDataUpdated(() => seen.push("主窗口"));
  main.nioAccount.onCommand((command: string) => seen.push(command));
  const panel = page("shim_tray.js");
  panel.nioTray.onRefresh(() => seen.push("面板"));
  main.nioDataUpdated();
  main.nioCommand("trips");
  panel.nioTrayRefresh();
  assert.deepEqual(seen, ["主窗口", "trips", "面板"]);
  for (const call of calls) assert.ok(call.slice(7) in main || call.slice(7) in panel, call);
});
