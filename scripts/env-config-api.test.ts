import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after } from "node:test";
import { startAppServer } from "./app-server.js";
import { MASKED_CONFIG_VALUE, isMaskedConfigValue, maskConfigSections } from "../src/lib/config-mask.js";
import { parseEnvFile } from "./env-file.js";

const dir = fs.mkdtempSync(path.join(os.tmpdir(), "nio-config-mask-"));

after(() => {
  fs.rmSync(dir, { recursive: true, force: true });
});

test("maskConfigSections masks secret-like keys and keeps other values", () => {
  const masked = maskConfigSections({
    vehicle: {
      NIO_VEHICLE_API_URL: "https://example.com/status?sign=secret",
      NIO_VEHICLE_ACCESS_TOKEN: "secret-token",
      NIO_VEHICLE_USER_AGENT: "NIO-App",
      NIO_VEHICLE_POLL_DAY_SEC: "1800",
    },
    change: {
      NIO_CHANGE_API_BODY: "{\"secret\":true}",
      NIO_CHANGE_MOBILEINFO: "secret-mobile",
    },
  });
  assert.equal(masked.vehicle.NIO_VEHICLE_API_URL, MASKED_CONFIG_VALUE);
  assert.equal(masked.vehicle.NIO_VEHICLE_ACCESS_TOKEN, MASKED_CONFIG_VALUE);
  assert.equal(masked.vehicle.NIO_VEHICLE_USER_AGENT, "NIO-App");
  assert.equal(masked.vehicle.NIO_VEHICLE_POLL_DAY_SEC, "1800");
  assert.equal(masked.change.NIO_CHANGE_API_BODY, MASKED_CONFIG_VALUE);
  assert.equal(masked.change.NIO_CHANGE_MOBILEINFO, MASKED_CONFIG_VALUE);
  assert.equal(isMaskedConfigValue(MASKED_CONFIG_VALUE), true);
  assert.equal(isMaskedConfigValue("secret"), false);
  assert.equal(isMaskedConfigValue(undefined), false);
});

test("desktop config API masks secrets and ignores masked values on save", async () => {
  const dataDir = path.join(dir, "data");
  const envFile = path.join(dir, "config.env");
  const envContent = [
    "NIO_VEHICLE_API_URL=https://example.com/status?sign=url-secret",
    "NIO_VEHICLE_ACCESS_TOKEN=vehicle-secret-token",
    "NIO_VEHICLE_USER_AGENT=NIO-App",
    "NIO_VEHICLE_POLL_DAY_SEC=1800",
    "NIO_CHANGE_API_BODY={\"mobile\":\"body-secret\"}",
    "NIO_CHANGE_MOBILEINFO=mobile-secret",
    "NIO_CHANGE_ACCESS_TOKEN=change-secret-token",
    "NIO_NOTIFY_WEBHOOK=https://hooks.example/webhook-secret",
    "NIO_MYSTERY_BOX_BLACKBOX=blackbox-secret",
    "NIO_AMAP_WEB_SERVICE_KEY=amap-secret-key",
    "NIO_CHECKIN_API_URL=https://example.com/checkin?code=checkin-secret",
  ].join("\n") + "\n";
  fs.writeFileSync(envFile, envContent, "utf8");

  const handle = await startAppServer({ staticDir: dir, dataDir, envFile });
  const base = `http://127.0.0.1:${handle.port}`;
  try {
    const response = await fetch(`${base}/api/config`);
    assert.equal(response.status, 200);
    const text = await response.text();
    for (const secret of [
      "url-secret", "vehicle-secret-token", "body-secret", "mobile-secret",
      "change-secret-token", "webhook-secret", "blackbox-secret", "amap-secret-key", "checkin-secret",
    ]) {
      assert.equal(text.includes(secret), false, `config response leaked ${secret}`);
    }
    const body = JSON.parse(text) as {
      ok: boolean;
      vehicle: Record<string, string>;
      change: Record<string, string>;
      map: Record<string, string>;
      general: Record<string, string>;
    };
    assert.equal(body.ok, true);
    assert.equal(body.vehicle.NIO_VEHICLE_API_URL, MASKED_CONFIG_VALUE);
    assert.equal(body.vehicle.NIO_VEHICLE_ACCESS_TOKEN, MASKED_CONFIG_VALUE);
    assert.equal(body.vehicle.NIO_NOTIFY_WEBHOOK, MASKED_CONFIG_VALUE);
    assert.equal(body.vehicle.NIO_MYSTERY_BOX_BLACKBOX, MASKED_CONFIG_VALUE);
    assert.equal(body.vehicle.NIO_VEHICLE_USER_AGENT, "NIO-App");
    assert.equal(body.vehicle.NIO_VEHICLE_POLL_DAY_SEC, "1800");
    assert.equal(body.change.NIO_CHANGE_API_BODY, MASKED_CONFIG_VALUE);
    assert.equal(body.change.NIO_CHANGE_MOBILEINFO, MASKED_CONFIG_VALUE);
    assert.equal(body.map.NIO_AMAP_WEB_SERVICE_KEY, MASKED_CONFIG_VALUE);
    assert.equal(body.general.NIO_TRAY_DISPLAY, "");

    // 只回传脱敏值时不应覆盖已保存的明文
    const unchanged = await fetch(`${base}/api/config/vehicle`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        NIO_VEHICLE_API_URL: MASKED_CONFIG_VALUE,
        NIO_VEHICLE_ACCESS_TOKEN: MASKED_CONFIG_VALUE,
      }),
    });
    assert.equal(unchanged.status, 200);
    const unchangedBody = (await unchanged.json()) as { ok: boolean; updated?: string[] };
    assert.equal(unchangedBody.ok, true);
    assert.deepEqual(unchangedBody.updated, []);

    // 修改非敏感字段时，脱敏字段保持原值
    const updated = await fetch(`${base}/api/config/vehicle`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({
        NIO_VEHICLE_POLL_DAY_SEC: "900",
        NIO_VEHICLE_ACCESS_TOKEN: MASKED_CONFIG_VALUE,
        NIO_VEHICLE_API_URL: MASKED_CONFIG_VALUE,
      }),
    });
    assert.equal(updated.status, 200);
    const result = (await updated.json()) as { ok: boolean; updated: string[] };
    assert.equal(result.ok, true);
    assert.deepEqual(result.updated, ["NIO_VEHICLE_POLL_DAY_SEC"]);

    const saved = parseEnvFile(fs.readFileSync(envFile, "utf8"));
    assert.equal(saved.NIO_VEHICLE_POLL_DAY_SEC, "900");
    assert.equal(saved.NIO_VEHICLE_ACCESS_TOKEN, "vehicle-secret-token");
    assert.equal(saved.NIO_VEHICLE_API_URL, "https://example.com/status?sign=url-secret");
  } finally {
    await handle.close();
  }
});
