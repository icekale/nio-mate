import fs from "node:fs";
import path from "node:path";
import { getChangePollIntervalSec, getVehiclePollInfo, parseEnvFromFile } from "./poll-interval.js";
import { isFetchRunning } from "./fetch-server.js";
import { getFetchLogSnapshot } from "./fetch-log.js";
import { readWelfareSnapshot } from "./fetch-welfare.js";
import { activeSession } from "./nio-session.js";
import { getCheckinFile } from "./paths.js";
import { localDayKey } from "../src/lib/date-utils.js";
import type { TrayDashboard } from "../src/lib/tray-panel.js";

function readJson<T>(filePath: string): T | null {
  try {
    if (!fs.existsSync(filePath)) return null;
    return JSON.parse(fs.readFileSync(filePath, "utf8")) as T;
  } catch {
    return null;
  }
}

function loadEnv(envFile: string): Record<string, string> {
  try {
    if (!fs.existsSync(envFile)) return {};
    return parseEnvFromFile(fs.readFileSync(envFile, "utf8"));
  } catch {
    return {};
  }
}

function numberOrNull(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function todayKey(now: number): string {
  return localDayKey(now);
}

export function buildTrayDashboard(opts: { dataDir: string; envFile: string; now?: number }): TrayDashboard {
  const now = opts.now ?? Date.now();
  const env = loadEnv(opts.envFile);
  const login = activeSession()?.login ?? null;
  const car = login?.vehicleId ? login.cars.find(item => item.id === login.vehicleId) ?? null : null;

  const vehiclePoll = getVehiclePollInfo(env, opts.dataDir, new Date(now));

  const rawVehicle = readJson<{
    data?: {
      status?: {
        soc_status?: {
          soc?: number;
          remaining_range?: number;
          remaining_actual_range?: number;
          charge_state?: number;
          charging_power?: number;
        };
        exterior_status?: { vehicle_state?: number; mileage?: number };
        hvac_status?: { temperature?: number; outside_temperature?: number };
        door_status?: Record<string, number>;
      };
    };
  }>(path.join(opts.dataDir, "vehicle.json"));
  const status = rawVehicle?.data?.status;
  const soc = status?.soc_status;
  const exterior = status?.exterior_status;
  const hvac = status?.hvac_status;
  const doors = status?.door_status;
  const meta = readJson<{ ok?: boolean; at?: number; error?: string | null }>(path.join(opts.dataDir, "last-fetch.json"));

  const doorKeys = [
    "door_ajar_front_left_status",
    "door_ajar_front_right_status",
    "door_ajar_rear_left_status",
    "door_ajar_rear_right_status",
    "engine_hood_ajar_status",
    "tailgate_ajar_status",
  ];
  const openDoors = doors
    ? doorKeys.filter(key => typeof doors[key] === "number" && doors[key] !== 1).length
    : null;

  const today = todayKey(now);
  const rawCheckin = readJson<{ checked_in?: boolean; continuous_days?: number; run_day?: string }>(getCheckinFile());
  const checkinToday = rawCheckin && rawCheckin.run_day === today ? rawCheckin : null;
  const welfare = readWelfareSnapshot();
  const claimableCenter = welfare?.center.tasks.filter(task => task.state === "claimable").length ?? 0;

  const running = isFetchRunning();
  const logSnapshot = getFetchLogSnapshot(running);

  return {
    ok: true,
    at: now,
    account: {
      loggedIn: Boolean(login),
      carName: car?.name ?? null,
      carModel: car?.model ?? null,
      cars: login?.cars ?? [],
      vehicleId: login?.vehicleId ?? null,
    },
    vehicle: {
      at: numberOrNull(meta?.at),
      ok: typeof meta?.ok === "boolean" ? meta.ok : null,
      error: typeof meta?.error === "string" ? meta.error : null,
      soc: numberOrNull(soc?.soc),
      range: numberOrNull(soc?.remaining_range),
      actualRange: numberOrNull(soc?.remaining_actual_range),
      vehicleState: numberOrNull(exterior?.vehicle_state),
      chargeState: numberOrNull(soc?.charge_state),
      chargingPower: numberOrNull(soc?.charging_power),
      mileage: numberOrNull(exterior?.mileage),
      insideTemp: numberOrNull(hvac?.temperature),
      outsideTemp: numberOrNull(hvac?.outside_temperature),
      locked: typeof doors?.vehicle_lock_status === "number" ? doors.vehicle_lock_status === 1 : null,
      openDoors,
    },
    checkin: {
      checkedIn: Boolean(checkinToday?.checked_in ?? (welfare?.checkin?.checkedIn && welfare.at && localDayKey(welfare.at) === today)),
      continuousDays:
        numberOrNull(checkinToday?.continuous_days) ?? welfare?.checkin?.continuousDays ?? 0,
      credit: welfare?.center.credit ?? welfare?.checkin?.credit ?? null,
      claimable: (welfare?.claimable.length ?? 0) + claimableCenter,
      boxes: welfare?.boxes.length ?? 0,
      welfareAt: welfare?.at ?? null,
      welfareError: welfare?.error ?? null,
    },
    poll: {
      vehicleReason: vehiclePoll.reason,
      vehicleReasonLabel: vehiclePoll.reasonLabel,
      vehicleIntervalSec: vehiclePoll.intervalSec,
      changeIntervalSec: getChangePollIntervalSec(env),
    },
    schedule: {
      vehicle: { ...logSnapshot.schedule.vehicle },
      change: { ...logSnapshot.schedule.change },
      checkin: { ...logSnapshot.schedule.checkin },
      welfare: { ...logSnapshot.schedule.welfare },
    },
    running: {
      all: logSnapshot.running.all,
      vehicle: logSnapshot.running.vehicle,
      change: logSnapshot.running.change,
      checkin: logSnapshot.running.checkin,
      welfare: logSnapshot.running.welfare,
    },
    logs: logSnapshot.logs.slice(0, 4).map(entry => ({
      at: entry.at,
      slot: entry.slot,
      level: entry.level,
      message: entry.message,
    })),
  };
}
