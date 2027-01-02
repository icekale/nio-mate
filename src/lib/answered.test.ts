import assert from "node:assert/strict";
import test from "node:test";
import { saveMapEnv } from "./env-config";

const reply = (body: string, status: number) => { globalThis.fetch = async () => new Response(body, { status }); };

test("服务器回的是代理的错误页时，写中文，不写浏览器的 JSON 报错", async () => {
  const before = globalThis.fetch;
  try {
    reply("<html>502 Bad Gateway</html>", 502);
    await assert.rejects(saveMapEnv({}), { message: "保存地图配置失败 (502)" });
    reply('{"ok":false,"error":"Key 不对"}', 400);
    await assert.rejects(saveMapEnv({}), { message: "Key 不对" });
    reply('{"ok":true}', 200);
    await saveMapEnv({});
  } finally { globalThis.fetch = before; }
});
