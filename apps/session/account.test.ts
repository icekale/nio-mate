import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { checked, garage, nextVisit, signedIn, verify } from './account.js';
import { AccountStore, type SiteLogin } from './storage.js';

const now = Date.now();
const minute = 60_000;
const site: SiteLogin = {
  login: { userId: 'user1', token: 'fixture-original-credential', expiresAt: now + 60 * minute },
  state: { cookies: [], origins: [] },
};
const saved = signedIn(site, now);

test('check before expiry, back off and schedule opaque sessions', () => {
  assert.equal(saved.nextAt, now + 50 * minute);
  assert.equal(nextVisit(now + minute, now), now + minute);
  assert.equal(nextVisit(null, now), now + 360 * minute);
});

test('unchanged cookie, longer lifetime and new credentials have distinct evidence', () => {
  const same = checked(saved, site, now);
  assert.equal(same.result, 'unchanged');
  assert.equal(same.login.lastRenewedAt, null);
  const longer = checked(same, { ...site, login: { ...site.login, expiresAt: now + 120 * minute } }, now + 1);
  assert.equal(longer.extendedAt, now + 1);
  assert.equal(longer.rotatedAt, null);
  const rotated = checked(longer, { ...site, login: { ...site.login, token: 'fixture-replacement' } }, now + 2);
  assert.equal(rotated.rotatedAt, now + 2);
  assert.equal(rotated.login.deviceId, same.login.deviceId);
  assert.equal(rotated.login.token, 'fixture-replacement');
});

test('missing, expired and other-account sessions never overwrite a saved login', () => {
  for (const candidate of [null, { ...site.login, userId: 'other' }, { ...site.login, expiresAt: now }]) {
    const result = checked(saved, candidate && { ...site, login: candidate }, now);
    assert.equal(result.result, 'reauth');
    assert.equal(result.login, saved.login);
    assert.equal(result.nextAt, 0);
  }
});

test('a new process can restore the encrypted state and rejects corruption', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'nio-dash-test-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const file = path.join(dir, 'account.enc');
  const key = path.join(dir, 'key');
  const store = new AccountStore(file, key);
  store.write(saved);
  const encrypted = readFileSync(file);
  assert.equal(encrypted.includes(site.login.token), false);
  assert.deepEqual(new AccountStore(file, key).read(), saved);
  encrypted[30] ^= 1;
  writeFileSync(file, encrypted);
  assert.throws(() => store.read());
  store.write(null);
  assert.equal(store.read(), null);
});

test('vehicle verification falls back to widget and only returns approved dashboard fields', async t => {
  const paths: string[] = [];
  t.mock.method(globalThis, 'fetch', async (url: URL, init: RequestInit) => {
    paths.push(url.pathname);
    assert.equal(init.method, 'GET');
    if (url.pathname.endsWith('/cars')) return Response.json({ result_code: 'success', data: [{ vehicle_id: 'fixture-car' }] });
    if (url.pathname.endsWith('/status')) return Response.json({ result_code: 'not_login' });
    return Response.json({ result_code: 'success', data: { vehicle_id: 'fixture-car', soc_status: { soc: 44 } } });
  });
  const { verification: result } = await verify(saved.login);
  assert.equal(paths.length, 3);
  assert.equal(result.source, 'widget');
  assert.equal(result.status, 'ok');
  assert.equal(result.cars, 1);
  assert.equal(result.reading?.soc, 44);
  assert.equal(result.reading?.locked, null);
  assert.ok(!JSON.stringify(result).includes('fixture'));
});

test('a selection follows its vehicle across reordering, renewal and removal', async t => {
  const one = { vehicle_id: 'car-one', display_name: 'Family', vehicle_profile: { model_type: 'ES6' } };
  const two = { vehicle_id: 'car-two', display_name: 'Family', vehicle_profile: { model_type: 'ET5 Touring' } };
  let list = [one, two, two];
  t.mock.method(globalThis, 'fetch', async (url: URL) => {
    if (url.pathname.endsWith('/cars')) return Response.json({ result_code: 'success', data: list });
    const id = url.pathname.split('/').at(-2);
    return Response.json({ result_code: 'success', data: {
      vehicle_id: id, soc: { soc: id === 'car-two' ? 0 : 85 }, position: { latitude: 12 },
    } });
  });
  const first = await verify(saved.login);
  const cars = garage(first.login);
  assert.deepEqual(cars.map(car => car.model), ['ES6', 'ET5T']);
  assert.notEqual(cars[0].key, cars[1].key);
  assert.ok(!JSON.stringify(cars).includes('car-one'));
  const second = await verify(first.login, two.vehicle_id);
  assert.equal(second.verification.reading?.soc, 0);
  assert.ok(!JSON.stringify(second.verification).includes('latitude'));
  list = [two, one];
  const renewed = checked({ ...saved, login: second.login }, site, now);
  const restored = await verify(renewed.login);
  assert.equal(garage(restored.login).find(car => car.selected)?.key, cars[1].key);
  list = [one];
  const removed = await verify(restored.login);
  assert.equal(removed.login.vehicleId, one.vehicle_id);
  assert.equal(removed.verification.reading?.soc, 85);
  list = [];
  const empty = await verify(removed.login);
  assert.equal(empty.login.vehicleId, null);
  assert.equal(empty.verification.status, 'no-cars');
});

test('mismatched and ambiguous widget responses cannot display another car', async t => {
  let widgetId: string | undefined = 'wrong-car';
  t.mock.method(globalThis, 'fetch', async (url: URL) => {
    if (url.pathname.endsWith('/cars')) return Response.json({ result_code: 'success', data: [
      { vehicle_id: 'wrong-car' }, { vehicle_id: 'selected' },
    ] });
    if (url.pathname.endsWith('/status')) return Response.json({ result_code: 'not_login' });
    assert.equal(url.searchParams.get('vehicle_id'), 'selected');
    return Response.json({ result_code: 'success', data: { vehicle_id: widgetId, soc_status: { soc: 70 } } });
  });
  for (widgetId of ['wrong-car', undefined]) {
    const result = await verify(saved.login, 'selected');
    assert.equal(result.login.vehicleId, 'selected');
    assert.equal(result.verification.status, 'unavailable');
    assert.equal(result.verification.reading, undefined);
  }
});
