import assert from "node:assert/strict";
import fs from "node:fs";
import test from "node:test";
import { buildApiRequestDetail } from "./fetch-log-detail.js";
import { notificationPayload, notifyConfigured } from "./notify.js";
import {
  DEFAULT_VEHICLE_ALERT_CONFIG,
  collectVehicleAlerts,
  readVehicleAlertConfig,
} from "./vehicle-alerts.js";

interface NotificationCase {
  name: string;
  url: string;
  title: string;
  body: string;
  tag: string;
  expected: unknown;
}

interface NotificationFixture {
  meta: { rule: string; notes: string[]; webhookEnv: string };
  now: number;
  cases: NotificationCase[];
}

const notifications = JSON.parse(
  fs.readFileSync(new URL("../fixtures/external/notifications.json", import.meta.url), "utf8"),
) as NotificationFixture;

test("notificationPayload matches the fixture for every webhook URL type", (t) => {
  t.mock.method(Date, "now", () => notifications.now);
  for (const item of notifications.cases) {
    assert.deepEqual(
      notificationPayload(item.url, item.title, item.body, item.tag),
      item.expected,
      item.name,
    );
  }
  const families = notifications.cases.map(item => item.name);
  for (const required of [
    "feishu_text",
    "larksuite_cn_text",
    "wecom_text",
    "dingtalk_text",
    "generic_with_body",
    "generic_title_only",
    "larksuite_com_falls_back_to_generic",
  ]) {
    assert.ok(families.includes(required), `fixture is missing ${required}`);
  }
});

test("notification payload generic JSON carries title, body, text, tag and Date.now()", (t) => {
  t.mock.method(Date, "now", () => notifications.now);
  const payload = notificationPayload(
    "https://hooks.example.com/nio-mate",
    "车辆电量偏低",
    "当前电量 15%，实际续航 68 km",
    "vehicle",
  );
  assert.deepEqual(payload, {
    title: "车辆电量偏低",
    body: "当前电量 15%，实际续航 68 km",
    text: "车辆电量偏低\n当前电量 15%，实际续航 68 km",
    tag: "vehicle",
    at: notifications.now,
  });
  assert.equal(
    (notificationPayload("https://hooks.example.com/nio-mate", "NIO Mate", "", "nio") as { text: string }).text,
    "NIO Mate",
  );
});

test("notifyConfigured only treats a non-empty trimmed NIO_NOTIFY_WEBHOOK as configured", () => {
  const previous = process.env.NIO_NOTIFY_WEBHOOK;
  try {
    delete process.env.NIO_NOTIFY_WEBHOOK;
    assert.equal(notifyConfigured(), false);
    process.env.NIO_NOTIFY_WEBHOOK = "   ";
    assert.equal(notifyConfigured(), false);
    process.env.NIO_NOTIFY_WEBHOOK = "https://hooks.example.com/nio-mate";
    assert.equal(notifyConfigured(), true);
  } finally {
    if (previous === undefined) delete process.env.NIO_NOTIFY_WEBHOOK;
    else process.env.NIO_NOTIFY_WEBHOOK = previous;
  }
});

test("vehicle alert defaults, env overrides, thresholds and cooldown are pinned", () => {
  assert.deepEqual(DEFAULT_VEHICLE_ALERT_CONFIG, {
    lowSoc: 20,
    tyreMinBar: 2.2,
    tyreMaxBar: 3.4,
    tyreMaxTemp: 75,
    cooldownMs: 6 * 60 * 60 * 1000,
  });
  assert.equal(DEFAULT_VEHICLE_ALERT_CONFIG.cooldownMs, 21_600_000);
  assert.deepEqual(readVehicleAlertConfig({}), DEFAULT_VEHICLE_ALERT_CONFIG);
  const custom = readVehicleAlertConfig({ NIO_ALERT_LOW_SOC: "15", NIO_ALERT_COOLDOWN_MIN: "30" });
  assert.equal(custom.lowSoc, 15);
  assert.equal(custom.cooldownMs, 30 * 60_000);
  assert.deepEqual(
    readVehicleAlertConfig({ NIO_ALERT_LOW_SOC: "-1", NIO_ALERT_COOLDOWN_MIN: "0" }),
    DEFAULT_VEHICLE_ALERT_CONFIG,
  );
  assert.equal(readVehicleAlertConfig({ NIO_ALERT_LOW_SOC: "0" }).lowSoc, 0);

  // Low battery: alert at soc <= lowSoc, suppressed while charging, disabled when lowSoc is 0.
  const low = (soc: number, charge_state: number) =>
    collectVehicleAlerts({ soc_status: { soc, charge_state } }, DEFAULT_VEHICLE_ALERT_CONFIG);
  assert.equal(low(20, 0).length, 1);
  assert.equal(low(21, 0).length, 0);
  assert.equal(low(12, 1).length, 0);
  assert.equal(low(12, 3).length, 1);
  assert.deepEqual(
    collectVehicleAlerts(
      { soc_status: { soc: 15, charge_state: 0, remaining_actual_range: 68 } },
      DEFAULT_VEHICLE_ALERT_CONFIG,
    ),
    [{ key: "low_battery", title: "车辆电量偏低", body: "当前电量 15%，实际续航 68 km", cooldownMs: 21_600_000 }],
  );
  assert.equal(
    collectVehicleAlerts(
      { soc_status: { soc: 0, charge_state: 0 } },
      { ...DEFAULT_VEHICLE_ALERT_CONFIG, lowSoc: 0 },
    ).filter(alert => alert.key === "low_battery").length,
    0,
  );

  // Unlocked: only while parked/charging with all monitored closures shut.
  const closed = {
    door_ajar_front_left_status: 1,
    door_ajar_front_right_status: 1,
    door_ajar_rear_left_status: 1,
    door_ajar_rear_right_status: 1,
    engine_hood_ajar_status: 1,
    tailgate_ajar_status: 1,
    second_charge_port_ajar_status: 1,
  };
  const unlocked = (vehicleState: number, doorOverride: Record<string, number> = {}) =>
    collectVehicleAlerts({
      exterior_status: { vehicle_state: vehicleState },
      door_status: { vehicle_lock_status: 0, ...closed, ...doorOverride },
    }, DEFAULT_VEHICLE_ALERT_CONFIG);
  assert.equal(unlocked(2).length, 1);
  assert.equal(unlocked(3).length, 1);
  assert.equal(unlocked(1).length, 0);
  assert.equal(unlocked(2, { tailgate_ajar_status: 0 }).length, 0);

  // Charge complete fires on charge_state === 2 and only on a rising edge.
  assert.deepEqual(collectVehicleAlerts({ soc_status: { charge_state: 2 } }, DEFAULT_VEHICLE_ALERT_CONFIG), [
    { key: "charge_complete", title: "充电完成", body: "车辆充电已完成", cooldownMs: null },
  ]);

  // Tyre pressure/temperature boundaries, with 0 treated as a missing sensor reading.
  const tyre = (press: number, temp = 30) => ({
    front_left_wheel_press_bar: press,
    front_left_wheel_temp: temp,
    front_right_wheel_press_bar: 2.5,
    front_right_wheel_temp: 30,
    rear_left_wheel_press_bar: 2.5,
    rear_left_wheel_temp: 30,
    rear_right_wheel_press_bar: 2.5,
    rear_right_wheel_temp: 30,
  });
  const tyres = (press: number, temp = 30) =>
    collectVehicleAlerts({ tyre_status: tyre(press, temp) }, DEFAULT_VEHICLE_ALERT_CONFIG);
  assert.equal(tyres(2.2).length, 0);
  assert.equal(tyres(2.19).length, 1);
  assert.equal(tyres(3.4).length, 0);
  assert.equal(tyres(3.41).length, 1);
  assert.equal(tyres(2.5, 75).length, 0);
  assert.equal(tyres(2.5, 76).length, 1);
  assert.equal(tyres(0, 0).length, 0);
});

test("buildApiRequestDetail trims and truncates bodies at exactly 32,000 characters", () => {
  const url = "https://example.test/api";
  const exact = "x".repeat(32_000);
  assert.deepEqual(buildApiRequestDetail({ url, body: `  ${exact}  ` }), {
    method: "GET",
    url,
    body: exact,
  });

  const over = "y".repeat(32_001);
  assert.deepEqual(buildApiRequestDetail({ url, method: "post", body: over }), {
    method: "POST",
    url,
    body: `${"y".repeat(32_000)}\n…[Body 已截断，共 32001 字符]`,
  });

  const overTrimmed = buildApiRequestDetail({ url, body: ` ${"z".repeat(32_005)} ` });
  assert.equal(overTrimmed.body, `${"z".repeat(32_000)}\n…[Body 已截断，共 32005 字符]`);
  assert.deepEqual(buildApiRequestDetail({ url, body: "   " }), { method: "GET", url, body: null });
  assert.deepEqual(buildApiRequestDetail({ url, body: null }), { method: "GET", url, body: null });

  const source = fs.readFileSync(new URL("./fetch-log-detail.ts", import.meta.url), "utf8");
  assert.ok(source.includes("const MAX_REQUEST_BODY_CHARS = 32_000;"));
});
