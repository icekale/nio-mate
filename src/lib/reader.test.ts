import assert from "node:assert/strict";
import test from "node:test";
import { setups } from "./reader";

const ADDRESS = "http://nas.local:17861/mcp", KEY = "nm_0123";

test("每种 AI 软件的写法都带上地址和密钥", () => {
  const all = setups(ADDRESS, KEY, false);
  assert.deepEqual(all.map(({ name }) => name), ["Claude Code", "Codex", "Cursor", "其他软件"]);
  for (const { texts } of all) assert.ok(texts.join("\n").includes(ADDRESS) && texts.join("\n").includes(`Bearer ${KEY}`));
  const cursor = JSON.parse(all[2]!.texts[0]!) as { mcpServers: Record<string, { url: string; headers: Record<string, string> }> };
  assert.deepEqual(cursor.mcpServers["nio-mate"], { url: ADDRESS, headers: { Authorization: `Bearer ${KEY}` } });
});

test("英文界面的地址让回答也用英文，问号在终端里要加引号", () => {
  const [claude] = setups(ADDRESS, KEY, true);
  assert.ok(claude!.texts[0]!.includes(`"${ADDRESS}?lang=en"`));
});
