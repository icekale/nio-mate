import { createHash } from 'node:crypto';
import type { VehicleResponse } from '../../src/lib/vehicle.js';
import { NioSession, type SavedLogin } from '../../scripts/nio-session.js';
import { discoverVehicles, fetchWithSession, vehicleUrl, widgetUrl, VehicleAccessError } from '../../scripts/nio-desktop-api.js';
import { NioAuthError, NioSignError } from '../../src/lib/nio-api-errors.js';
import { normalizeRvsVehiclePayload } from '../../src/lib/rvs-normalize.js';
import type { SavedAccount, SiteLogin } from './storage.js';

const minute = 60_000;
export function nextVisit(expiresAt: number | null, now: number) {
  if (!expiresAt) return now + 360 * minute;
  if (now < expiresAt - 10 * minute) return expiresAt - 10 * minute;
  if (now >= expiresAt) return now + 5 * minute;
  return Math.min(expiresAt, now + 5 * minute);
}

export function signedIn(site: SiteLogin, now: number): SavedAccount {
  const session = new NioSession(async () => null, () => {});
  session.connect(site.login);
  return {
    login: session.login!, state: site.state, checkedAt: null, rotatedAt: null, extendedAt: null,
    nextAt: nextVisit(site.login.expiresAt, now), result: 'initial',
  };
}

// Track a real credential rotation separately from a longer cookie lifetime.
export function checked(prior: SavedAccount, site: SiteLogin | null, now: number): SavedAccount {
  const old = prior.login;
  const changed = site && site.login.token !== old.token;
  if (!site || (site.login.expiresAt && site.login.expiresAt <= now) ||
      (old.userId && site.login.userId !== old.userId) || (changed && !old.userId)) {
    return { ...prior, checkedAt: now, result: 'reauth', nextAt: 0 };
  }
  const extended = old.expiresAt && (site.login.expiresAt ?? 0) > old.expiresAt;
  const result = changed ? 'rotated' : extended ? 'extended' : 'unchanged';
  const login = { ...old, ...site.login };
  if (!changed && !login.expiresAt) login.expiresAt = old.expiresAt;
  if (result !== 'unchanged') login.lastRenewedAt = now;
  return {
    result, login, state: site.state, checkedAt: now,
    rotatedAt: changed ? now : prior.rotatedAt, extendedAt: result === 'extended' ? now : prior.extendedAt,
    nextAt: nextVisit(login.expiresAt, now),
  };
}

export interface Verification {
  status: 'ok' | 'denied' | 'error' | 'no-cars' | 'unavailable';
  cars?: number;
  stale?: boolean;
  source?: 'widget' | 'status';
  at: number;
  reading?: ReturnType<typeof readVehicle>;
}

// Whitelist dashboard fields. Missing readings must never become zero, unlocked or closed.
function number(value: unknown) {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function flag(value: unknown) {
  if (value === true || value === 1) return true;
  if (value === false || value === 0) return false;
  return null;
}

export function readVehicle(raw: Record<string, unknown>, id: string, requireId: boolean) {
  const { data } = normalizeRvsVehiclePayload(raw) as {
    data?: { vehicle_id?: string; status?: Partial<VehicleResponse['data']['status']> };
  };
  const status = data?.status;
  const ids = [data?.vehicle_id, status?.vehicle_id].filter(Boolean);
  if ((requireId && !ids.length) || ids.some(value => value !== id)) return;
  const battery = status?.soc_status;
  const soc = number(battery?.soc);
  if (soc === null || soc < 0 || soc > 100) return;
  const sampled = number(battery?.sample_time);
  const doors = status?.door_status;
  const windows = status?.window_status;
  const tyres = status?.tyre_status;
  const corners = ['front_left', 'front_right', 'rear_left', 'rear_right'];
  return {
    sampledAt: sampled && sampled > 0 ? (sampled < 1e11 ? sampled * 1000 : sampled) : null,
    soc, range: number(battery?.remaining_range), actualRange: number(battery?.remaining_actual_range),
    charge: number(battery?.charge_state), power: number(battery?.charging_power),
    mileage: number(status?.exterior_status?.mileage), state: number(status?.exterior_status?.vehicle_state),
    inside: number(status?.hvac_status?.temperature), outside: number(status?.hvac_status?.outside_temperature),
    climate: flag(status?.hvac_status?.air_conditioner_on), locked: flag(doors?.vehicle_lock_status),
    trunkClosed: flag(doors?.tailgate_ajar_status), hoodClosed: flag(doors?.engine_hood_ajar_status),
    doorsClosed: corners.map(side => flag(doors?.['door_ajar_' + side + '_status'])),
    windows: corners.map(side => number(windows?.['win_' + side + '_posn'])),
    pressures: corners.map(side => number(tyres?.[side + '_wheel_press_bar'])),
  };
}

// An opaque handle remains stable across list reordering. A raw vehicle ID never crosses the local API.
export function vehicleKey(login: SavedLogin, id: string) {
  return createHash('sha256').update(login.profile + ':' + id).digest('hex').slice(0, 24);
}

export function garage(login: SavedLogin) {
  return login.cars.map(({ id, name, model }) => ({
    key: vehicleKey(login, id), name, model, selected: id === login.vehicleId,
  }));
}

export async function verify(login: SavedLogin, selection?: string, useSavedList = false) {
  const session = new NioSession(async () => null, () => {});
  session.restore(login);
  let updated = login;
  let payload: Record<string, unknown> | undefined;
  const result = (status: Verification['status'], details: Partial<Verification> = {}) => ({
    login: updated, payload,
    verification: { status, at: Date.now(), cars: updated.cars.length, ...details } as Verification,
  });
  try {
    const cars = useSavedList ? login.cars : await discoverVehicles(session);
    const id = cars.find(car => car.id === (selection ?? login.vehicleId))?.id ?? cars[0]?.id ?? null;
    updated = { ...login, cars, vehicleId: id };
    if (!id) return result('no-cars');
    for (const source of ['status', 'widget'] as const) {
      try {
        const url = source === 'status' ? vehicleUrl(id) : widgetUrl(id);
        const response = await fetchWithSession(session, url, { method: 'GET' });
        if (!response.ok) continue;
        const raw = await response.json();
        if (!['success', '0000'].includes(raw?.result_code ?? raw?.resultCode)) continue;
        const reading = readVehicle(raw, id, source === 'widget' && cars.length > 1);
        if (reading) {
          payload = raw;
          return result('ok', { source, reading });
        }
      } catch (error) {
        if (!(error instanceof VehicleAccessError)) throw error;
      }
    }
    return result('unavailable');
  } catch (error) {
    if (error instanceof NioAuthError) return result('denied');
    if (error instanceof NioSignError) return result('unavailable');
    return result('error');
  }
}
