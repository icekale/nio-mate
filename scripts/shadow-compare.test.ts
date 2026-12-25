import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  canonicalize,
  compareSnapshots,
  normalize,
  runTsScenario,
  selectOutputs,
  VOLATILE_FIELDS,
} from "./shadow-compare.js";

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SCENARIOS_DIR = path.join(REPO_ROOT, "fixtures", "shadow", "scenarios");

interface MutableSnapshot {
  scenario: string;
  tz: string;
  now: number;
  exportedAt?: number;
  outputs: {
    drives: Array<Record<string, unknown>>;
    states: Array<Record<string, unknown>>;
    geofences: Array<Record<string, unknown>>;
    charge1Detail: { session: Record<string, unknown>; samples: Array<Record<string, unknown>> };
    energySessions: { sessions: Array<Record<string, unknown>>; total: number };
    [key: string]: unknown;
  };
}

function readJson<T>(filePath: string): T {
  return JSON.parse(fs.readFileSync(filePath, "utf8")) as T;
}

function cloneSnapshot(snapshot: MutableSnapshot): MutableSnapshot {
  return JSON.parse(JSON.stringify(snapshot)) as MutableSnapshot;
}

const scenarioIds = fs.readdirSync(SCENARIOS_DIR, { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && fs.existsSync(path.join(SCENARIOS_DIR, entry.name, "manifest.json")))
  .map((entry) => entry.name)
  .sort();

test("fixtures/shadow contains the required scenario corpus", () => {
  assert.ok(scenarioIds.length >= 3, `expected at least 3 scenarios, got ${scenarioIds.join(", ")}`);
  for (const required of ["charge-drive-charge", "swap-order-enrichment", "edge-cases"]) {
    assert.ok(scenarioIds.includes(required), `missing scenario ${required}`);
  }
});

for (const scenarioId of scenarioIds) {
  test(`scenario ${scenarioId}: TS oracle is deterministic and matches expected.json`, async () => {
    const scenarioDir = path.join(SCENARIOS_DIR, scenarioId);
    const manifestPath = path.join(scenarioDir, "manifest.json");
    const expectedPath = path.join(scenarioDir, "expected.json");
    assert.ok(
      fs.existsSync(expectedPath),
      `missing expected.json for ${scenarioId}; run: tsx scripts/shadow-compare.ts --scenario ${scenarioId} --update`,
    );

    const manifest = readJson<{ scenario: string; tz: string; now: number }>(manifestPath);
    const expected = readJson<MutableSnapshot>(expectedPath);

    const first = await runTsScenario(manifestPath);
    const second = await runTsScenario(manifestPath);
    assert.deepEqual(second, first, "two independent TS runs must produce identical snapshots");

    assert.deepEqual(Object.keys(first), ["scenario", "tz", "now", "outputs"]);
    assert.equal(first.scenario, scenarioId);
    assert.equal(first.scenario, manifest.scenario);
    assert.equal(first.tz, "Asia/Shanghai");
    assert.equal(first.tz, manifest.tz);
    assert.equal(first.now, manifest.now);

    const result = compareSnapshots(expected, first);
    assert.equal(result.equal, true, `canonical compare failed: ${JSON.stringify(result.diffs, null, 2)}`);
    assert.deepEqual(
      first,
      expected,
      `expected.json is stale for ${scenarioId}; regenerate with: tsx scripts/shadow-compare.ts --scenario ${scenarioId} --update`,
    );
  });
}

// ---------------------------------------------------------------------------
// 变异校验：注入已知差异时必须失败并给出稳定 diff path
// ---------------------------------------------------------------------------

test("mutation validation: number beyond tolerance fails, within tolerance passes, integers stay exact", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );

  const beyond = cloneSnapshot(expected);
  const distanceBefore = beyond.outputs.drives[0].distanceKm;
  assert.equal(typeof distanceBefore, "number");
  beyond.outputs.drives[0].distanceKm = (distanceBefore as number) + 0.5;
  const beyondResult = compareSnapshots(expected, beyond);
  assert.equal(beyondResult.equal, false);
  const distanceDiff = beyondResult.diffs.find((d) => d.path === "$.outputs.drives[0].distanceKm");
  assert.ok(distanceDiff, `expected diff at $.outputs.drives[0].distanceKm, got ${JSON.stringify(beyondResult.diffs)}`);
  assert.equal(distanceDiff.reason, "number-mismatch");
  assert.equal(distanceDiff.expected, distanceBefore);
  assert.equal(distanceDiff.actual, (distanceBefore as number) + 0.5);

  const within = cloneSnapshot(expected);
  within.outputs.drives[0].distanceKm = (distanceBefore as number) + 0.004;
  assert.equal(compareSnapshots(expected, within).equal, true);

  const integerMutation = cloneSnapshot(expected);
  const durationBefore = integerMutation.outputs.drives[0].durationMin;
  integerMutation.outputs.drives[0].durationMin = (durationBefore as number) + 1;
  const integerResult = compareSnapshots(expected, integerMutation);
  assert.equal(integerResult.equal, false);
  const integerDiff = integerResult.diffs.find((d) => d.path === "$.outputs.drives[0].durationMin");
  assert.ok(integerDiff);
  assert.equal(integerDiff.reason, "number-mismatch");
});

test("mutation validation: string change is reported with its path", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );
  const mutated = cloneSnapshot(expected);
  mutated.outputs.charge1Detail.session.costSource = "manual";
  const result = compareSnapshots(expected, mutated);
  assert.equal(result.equal, false);
  const diff = result.diffs.find((d) => d.path === "$.outputs.charge1Detail.session.costSource");
  assert.ok(diff, `expected diff path missing: ${JSON.stringify(result.diffs)}`);
  assert.equal(diff.reason, "value-mismatch");
  assert.equal(diff.expected, "geofence");
  assert.equal(diff.actual, "manual");
});

test("mutation validation: array item removal and replacement fail", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );

  const removed = cloneSnapshot(expected);
  removed.outputs.geofences.pop();
  const removedResult = compareSnapshots(expected, removed);
  assert.equal(removedResult.equal, false);
  const lengthDiff = removedResult.diffs.find((d) => d.path === "$.outputs.geofences.length");
  assert.ok(lengthDiff, `expected array-length diff: ${JSON.stringify(removedResult.diffs)}`);
  assert.equal(lengthDiff.reason, "array-length");
  assert.equal(lengthDiff.expected, 2);
  assert.equal(lengthDiff.actual, 1);

  const replaced = cloneSnapshot(expected);
  replaced.outputs.drives[0] = { ...replaced.outputs.drives[0], id: "drive:mutated" };
  const replacedResult = compareSnapshots(expected, replaced);
  assert.equal(replacedResult.equal, false);
  const itemDiff = replacedResult.diffs.find((d) => d.path === "$.outputs.drives[0].id");
  assert.ok(itemDiff, `expected diff on replaced array item: ${JSON.stringify(replacedResult.diffs)}`);
  assert.equal(itemDiff.reason, "value-mismatch");
});

test("mutation validation: extra and missing object keys are reported", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );

  const extra = cloneSnapshot(expected);
  extra.outputs.drives[0].unexpectedField = 1;
  const extraResult = compareSnapshots(expected, extra);
  assert.equal(extraResult.equal, false);
  const extraDiff = extraResult.diffs.find((d) => d.path === "$.outputs.drives[0].unexpectedField");
  assert.ok(extraDiff, `expected extra-key diff: ${JSON.stringify(extraResult.diffs)}`);
  assert.equal(extraDiff.reason, "extra-key");
  assert.equal(extraDiff.expected, null);
  assert.equal(extraDiff.actual, 1);

  const missing = cloneSnapshot(expected);
  const missingKey = missing.outputs.drives[0].durationMin;
  Reflect.deleteProperty(missing.outputs.drives[0], "durationMin");
  const missingResult = compareSnapshots(expected, missing);
  assert.equal(missingResult.equal, false);
  const missingDiff = missingResult.diffs.find((d) => d.path === "$.outputs.drives[0].durationMin");
  assert.ok(missingDiff, `expected missing-key diff: ${JSON.stringify(missingResult.diffs)}`);
  assert.equal(missingDiff.reason, "missing-key");
  assert.equal(missingDiff.expected, missingKey);
  assert.equal(missingDiff.actual, null);
});

test("canonicalize strips volatile fields, sorts object keys and arrays, and leaves inputs untouched", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );

  const volatile = cloneSnapshot(expected);
  volatile.outputs.charge1Detail.session.createdAt = 1;
  volatile.outputs.charge1Detail.session.updatedAt = 2;
  volatile.outputs.geofences[0].createdAt = 3;
  volatile.outputs.geofences[0].updatedAt = 4;
  volatile.exportedAt = 5;
  assert.equal(compareSnapshots(expected, volatile).equal, true);

  assert.equal(
    compareSnapshots(
      { createdAt: 1, updatedAt: 2, checkedAt: 3, created_at: 4, updated_at: 5, checked_at: 6, exportedAt: 7, value: 1 },
      { createdAt: 10, updatedAt: 20, checkedAt: 30, created_at: 40, updated_at: 50, checked_at: 60, exportedAt: 70, value: 1 },
    ).equal,
    true,
  );
  assert.ok(VOLATILE_FIELDS.includes("created_at"));
  assert.ok(VOLATILE_FIELDS.includes("updated_at"));
  assert.ok(VOLATILE_FIELDS.includes("checked_at"));
  assert.ok(VOLATILE_FIELDS.includes("exportedAt"));
  assert.ok(VOLATILE_FIELDS.includes("createdAt"));
  assert.ok(VOLATILE_FIELDS.includes("updatedAt"));

  const before = JSON.stringify(expected);
  const reordered = cloneSnapshot(expected);
  reordered.outputs.geofences.reverse();
  reordered.outputs.states.reverse();
  reordered.outputs.drives.reverse();
  assert.equal(compareSnapshots(expected, reordered).equal, true);
  assert.equal(JSON.stringify(expected), before, "compareSnapshots must not mutate expected");

  const canonical = canonicalize({ b: 1, a: { d: 2, c: 3, updatedAt: 9 } }) as Record<string, unknown>;
  assert.deepEqual(Object.keys(canonical), ["a", "b"]);
  assert.deepEqual(Object.keys(canonical.a as Record<string, unknown>), ["c", "d"]);
  assert.deepEqual(normalize({ b: 1, a: { d: 2, c: 3, updatedAt: 9 } }), canonical);
});

test("selectOutputs projects a subset and missing outputs still fail comparison", () => {
  const expected = readJson<MutableSnapshot>(
    path.join(SCENARIOS_DIR, "charge-drive-charge", "expected.json"),
  );
  const names = ["drives", "states", "updates"] as const;
  const projectedExpected = selectOutputs(expected, names);
  assert.deepEqual(Object.keys(projectedExpected.outputs as Record<string, unknown>), [...names]);
  assert.equal(compareSnapshots(projectedExpected, selectOutputs(expected, names)).equal, true);

  const partial = selectOutputs(expected, names);
  delete (partial.outputs as Record<string, unknown>).updates;
  const missing = compareSnapshots(projectedExpected, partial);
  assert.equal(missing.equal, false);
  assert.ok(
    missing.diffs.some((diff) => diff.path === "$.outputs.updates" && diff.reason === "missing-key"),
    `expected missing-key diff: ${JSON.stringify(missing.diffs)}`,
  );
});
