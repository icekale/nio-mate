import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after, beforeEach } from "node:test";
import {
  getCheckinFile,
  getCheckinHistoryFile,
  getCheckinMetaFile,
  getDataDir,
  getHistoryFile,
  getVehicleFile,
  getWelfareFile,
} from "./paths.js";
import { NioSession, type SavedLogin, setDesktopSession } from "./nio-session.js";
import {
  DEFAULT_VEHICLE,
  LEGACY_VEHICLE_DIR,
  LOCAL_PROFILE,
  canonicalScope,
  resolveVehicleDataDir,
  vehicleDirName,
} from "./scope.js";

const root = fs.mkdtempSync(path.join(os.tmpdir(), "nio-scope-"));
const originalDataDir = process.env.NIO_DATA_DIR;

function sessionWith(login: { profile?: string; vehicleId?: string | null }): NioSession {
  const session = new NioSession(async () => null, () => {});
  session.restore({
    token: "test-scope-token",
    expiresAt: null,
    userId: "test-scope-user",
    deviceId: "test-scope-device",
    cars: [],
    lastRenewedAt: null,
    profile: login.profile ?? LOCAL_PROFILE,
    vehicleId: login.vehicleId ?? null,
  } satisfies SavedLogin);
  return session;
}

beforeEach(() => {
  process.env.NIO_DATA_DIR = path.join(fs.mkdtempSync(path.join(root, "case-")), "data");
  setDesktopSession(null);
});

after(() => {
  setDesktopSession(null);
  if (originalDataDir === undefined) delete process.env.NIO_DATA_DIR;
  else process.env.NIO_DATA_DIR = originalDataDir;
  fs.rmSync(root, { recursive: true, force: true });
});

test("canonicalScope normalizes missing, partial and explicit scopes", () => {
  assert.equal(LOCAL_PROFILE, "local");
  assert.equal(DEFAULT_VEHICLE, "default");
  assert.equal(LEGACY_VEHICLE_DIR, "account");

  assert.deepEqual(canonicalScope(), { profile: "local", vehicleId: "default" });
  assert.deepEqual(canonicalScope(null), { profile: "local", vehicleId: "default" });
  assert.deepEqual(canonicalScope({}), { profile: "local", vehicleId: "default" });
  assert.deepEqual(canonicalScope({ profile: "", vehicleId: "" }), {
    profile: "local",
    vehicleId: "default",
  });
  assert.deepEqual(canonicalScope({ profile: "abc" }), { profile: "abc", vehicleId: "default" });
  assert.deepEqual(canonicalScope({ profile: "abc", vehicleId: null }), {
    profile: "abc",
    vehicleId: "default",
  });
  assert.deepEqual(canonicalScope({ vehicleId: "car-1" }), { profile: "local", vehicleId: "car-1" });
  assert.deepEqual(canonicalScope({ profile: "local", vehicleId: "default" }), {
    profile: "local",
    vehicleId: "default",
  });
  assert.deepEqual(canonicalScope({ profile: "abc", vehicleId: "car-1" }), {
    profile: "abc",
    vehicleId: "car-1",
  });
});

test("vehicleDirName falls back to default only when vehicleId is missing", () => {
  assert.equal(vehicleDirName("car-1"), "car-1");
  assert.equal(vehicleDirName("default"), "default");
  assert.equal(vehicleDirName(undefined), "default");
  assert.equal(vehicleDirName(null), "default");
  assert.equal(vehicleDirName(""), "default");
});

test("resolveVehicleDataDir keeps the base dir without a login and maps partial logins canonically", () => {
  const base = path.join(root, "helper", "data");
  assert.equal(resolveVehicleDataDir(base, null), base);
  assert.equal(resolveVehicleDataDir(base, undefined), base);
  assert.equal(
    resolveVehicleDataDir(base, { vehicleId: "car-1" }),
    path.join(path.dirname(base), "profiles", "local", "car-1"),
  );
  assert.equal(
    resolveVehicleDataDir(base, { profile: "abc" }),
    path.join(path.dirname(base), "profiles", "abc", "default"),
  );
});

test("without a session the base data dir and account-scoped files stay unchanged", () => {
  const base = path.join(root, "no-session", "data");
  process.env.NIO_DATA_DIR = base;
  setDesktopSession(null);
  assert.equal(getDataDir(), base);
  assert.equal(getVehicleFile(), path.join(base, "vehicle.json"));
  assert.equal(getHistoryFile(), path.join(base, "history.json"));
  assert.equal(getCheckinFile(), path.join(base, "checkin.json"));
  assert.equal(getCheckinMetaFile(), path.join(base, "last-fetch-checkin.json"));
  assert.equal(getCheckinHistoryFile(), path.join(base, "checkin-history.json"));
  assert.equal(getWelfareFile(), path.join(base, "welfare.json"));

  // A session object without a login is equivalent to no session.
  setDesktopSession(new NioSession(async () => null, () => {}));
  assert.equal(getDataDir(), base);
});

test("a selected vehicle resolves under profiles/<profile>/<vehicleId> and shares account files", () => {
  const base = path.join(root, "selected", "data");
  process.env.NIO_DATA_DIR = base;
  setDesktopSession(sessionWith({ profile: "p1", vehicleId: "car-a" }));

  const profilesDir = path.join(path.dirname(base), "profiles", "p1");
  const vehicleDir = path.join(profilesDir, "car-a");
  assert.equal(getDataDir(), vehicleDir);
  assert.equal(getVehicleFile(), path.join(vehicleDir, "vehicle.json"));
  assert.equal(getHistoryFile(), path.join(vehicleDir, "history.json"));
  assert.equal(getCheckinFile(), path.join(profilesDir, "checkin.json"));
  assert.equal(getCheckinMetaFile(), path.join(profilesDir, "last-fetch-checkin.json"));
  assert.equal(getCheckinHistoryFile(), path.join(profilesDir, "checkin-history.json"));
  assert.equal(getWelfareFile(), path.join(profilesDir, "welfare.json"));
});

test("a profile without a selected vehicle uses the canonical default dir", () => {
  const base = path.join(root, "default", "data");
  process.env.NIO_DATA_DIR = base;
  setDesktopSession(sessionWith({ profile: "p2", vehicleId: null }));

  const profilesDir = path.join(path.dirname(base), "profiles", "p2");
  assert.equal(getDataDir(), path.join(profilesDir, "default"));
  assert.equal(getVehicleFile(), path.join(profilesDir, "default", "vehicle.json"));
  assert.equal(getCheckinFile(), path.join(profilesDir, "checkin.json"));
  assert.equal(fs.existsSync(path.join(profilesDir, "default")), false);
});

test("an existing legacy account dir is used until the canonical default dir exists", () => {
  const base = path.join(root, "legacy", "data");
  process.env.NIO_DATA_DIR = base;
  const profilesDir = path.join(path.dirname(base), "profiles", "p3");
  const legacy = path.join(profilesDir, LEGACY_VEHICLE_DIR);
  const canonical = path.join(profilesDir, DEFAULT_VEHICLE);
  fs.mkdirSync(legacy, { recursive: true });
  fs.writeFileSync(path.join(legacy, "vehicle.json"), JSON.stringify({ legacy: true }));

  setDesktopSession(sessionWith({ profile: "p3", vehicleId: null }));
  assert.equal(getDataDir(), legacy);
  assert.equal(getVehicleFile(), path.join(legacy, "vehicle.json"));
  assert.equal(JSON.parse(fs.readFileSync(getVehicleFile(), "utf8")).legacy, true);
  assert.equal(getCheckinFile(), path.join(profilesDir, "checkin.json"));
  assert.equal(fs.existsSync(canonical), false, "resolving the path must not rename or create dirs");

  // A second read stays on the legacy dir: no auto-rename.
  assert.equal(getDataDir(), legacy);
  assert.equal(fs.existsSync(legacy), true);
  assert.equal(fs.existsSync(canonical), false);

  // Once a canonical dir exists it wins, while the legacy dir is left untouched.
  fs.mkdirSync(canonical, { recursive: true });
  assert.equal(getDataDir(), canonical);
  assert.equal(fs.existsSync(legacy), true);
});

test("a selected vehicle ignores a legacy account dir for the same profile", () => {
  const base = path.join(root, "selected-legacy", "data");
  process.env.NIO_DATA_DIR = base;
  const profilesDir = path.join(path.dirname(base), "profiles", "p4");
  fs.mkdirSync(path.join(profilesDir, LEGACY_VEHICLE_DIR), { recursive: true });
  setDesktopSession(sessionWith({ profile: "p4", vehicleId: "car-b" }));
  assert.equal(getDataDir(), path.join(profilesDir, "car-b"));
});

test("legacy fallback is isolated to the profile that owns the account dir", () => {
  const base = path.join(root, "legacy-isolation", "data");
  process.env.NIO_DATA_DIR = base;
  const profilesRoot = path.join(path.dirname(base), "profiles");
  fs.mkdirSync(path.join(profilesRoot, "alice", LEGACY_VEHICLE_DIR), { recursive: true });

  setDesktopSession(sessionWith({ profile: "bob", vehicleId: null }));
  assert.equal(getDataDir(), path.join(profilesRoot, "bob", DEFAULT_VEHICLE));

  setDesktopSession(sessionWith({ profile: "alice", vehicleId: null }));
  assert.equal(getDataDir(), path.join(profilesRoot, "alice", LEGACY_VEHICLE_DIR));
});

test("profiles and vehicles resolve to isolated directories with account files shared per profile", () => {
  const base = path.join(root, "isolation", "data");
  process.env.NIO_DATA_DIR = base;
  const profilesRoot = path.join(path.dirname(base), "profiles");

  setDesktopSession(sessionWith({ profile: "alice", vehicleId: "car-1" }));
  const aliceCar1 = getDataDir();
  assert.equal(aliceCar1, path.join(profilesRoot, "alice", "car-1"));
  fs.mkdirSync(aliceCar1, { recursive: true });
  fs.mkdirSync(path.dirname(getCheckinFile()), { recursive: true });
  fs.writeFileSync(getVehicleFile(), JSON.stringify({ car: "car-1" }));
  fs.writeFileSync(getCheckinFile(), JSON.stringify({ checked_in: true }));

  setDesktopSession(sessionWith({ profile: "alice", vehicleId: "car-2" }));
  const aliceCar2 = getDataDir();
  assert.equal(aliceCar2, path.join(profilesRoot, "alice", "car-2"));
  assert.notEqual(aliceCar2, aliceCar1);
  assert.equal(fs.existsSync(getVehicleFile()), false);
  assert.equal(getCheckinFile(), path.join(profilesRoot, "alice", "checkin.json"));
  assert.equal(JSON.parse(fs.readFileSync(getCheckinFile(), "utf8")).checked_in, true);

  setDesktopSession(sessionWith({ profile: "bob", vehicleId: "car-1" }));
  assert.equal(getDataDir(), path.join(profilesRoot, "bob", "car-1"));
  assert.equal(fs.existsSync(getVehicleFile()), false);
  assert.equal(getCheckinFile(), path.join(profilesRoot, "bob", "checkin.json"));
  assert.equal(fs.existsSync(getCheckinFile()), false);
});
