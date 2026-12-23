import { readFileSync } from 'node:fs';
import type { IncomingMessage, ServerResponse } from 'node:http';
import { createAppServices } from '../../scripts/app-server.js';
import { CHANGE_ENV_KEYS, MAP_ENV_KEYS, VEHICLE_ENV_KEYS, TRAY_ENV_KEYS } from '../../scripts/env-file.js';
import { currentCheckin } from '../../scripts/fetch-checkin.js';
import { currentWelfare } from '../../scripts/fetch-welfare.js';
import { isStockWatchRunning } from '../../scripts/fetch-log.js';
import { isFetchRunning, withLock } from '../../scripts/fetch-server.js';
import { persistVehicle } from '../../scripts/fetch-vehicle.js';
import { getStockWatchFile, hasStockWatchAuth } from '../../scripts/stock-watch.js';
import { NioSession, setDesktopSession, type SavedLogin } from '../../scripts/nio-session.js';
import { getVehicleFile, getVehicleMetaFile } from '../../scripts/paths.js';
import { readVehicle, type Verification } from './account.js';

const dataFiles = new Set([
  'vehicle', 'history', 'change', 'checkin', 'checkin-history', 'last-fetch', 'last-fetch-change', 'last-fetch-checkin', 'welfare',
  'daily', 'journey', 'daily-history', 'journey-history', 'power', 'stock-watch',
].map(name => '/data/' + name + '.json'));

export class Workspace {
  private services?: ReturnType<typeof createAppServices>;
  private session: NioSession;

  constructor(readonly onUpdated: () => void, onExpired: () => void) {
    // The Docker browser owns renewals and the encrypted account store.
    this.session = new NioSession(async () => { onExpired(); return null; }, () => {});
  }

  get busy() {
    return !!this.services?.isWriting() || isFetchRunning().all || !!currentCheckin() || !!currentWelfare() || isStockWatchRunning();
  }

  activate(login: SavedLogin | null) {
    const previous = this.session.login;
    if (previous?.profile !== login?.profile) {
      this.services?.stop();
      this.services = undefined;
      for (const key of [...VEHICLE_ENV_KEYS, ...CHANGE_ENV_KEYS, ...MAP_ENV_KEYS, ...TRAY_ENV_KEYS,
        'NIO_STOCK_WATCH_TOKEN', 'NIO_STOCK_WATCH_COOKIE', 'NIO_STOCK_WATCH_POLL_SEC']) delete process.env[key];
    }
    this.session.restore(login);
    setDesktopSession(login ? this.session : null);
    if (!login) return;
    if (!this.services) {
      this.services = createAppServices({
        staticDir: 'web', dataDir: '/data/data', envFile: '/data/profiles/' + login.profile + '/config.env',
        enableScheduler: true, deferInitialTick: true, onDataUpdated: this.onUpdated,
      });
    }
    if (previous?.vehicleId !== login.vehicleId || previous?.profile !== login.profile) {
      this.services.rescheduleVehicle(false);
      this.services.armChangeSchedule();
    }
  }

  alerts() {
    if (!this.session.login || !hasStockWatchAuth()) return [];
    try {
      const stock = JSON.parse(readFileSync(getStockWatchFile(), 'utf8'));
      return stock.items.filter((item: { alert: boolean }) => item.alert)
        .map(({ id, name, label, at }: { id: string; name: string; label: string; at: number }) => ({ id, name, label, at }));
    } catch { return []; }
  }

  cached(): Verification | undefined {
    const login = this.session.login;
    if (!login?.vehicleId) return;
    try {
      const meta = JSON.parse(readFileSync(getVehicleMetaFile(), 'utf8'));
      const raw = JSON.parse(readFileSync(getVehicleFile(), 'utf8'));
      const reading = readVehicle(raw, login.vehicleId, meta.source !== 'status' && login.cars.length > 1);
      if (reading) return { status: 'ok', at: meta.at, source: meta.source, stale: !meta.ok, reading, cars: login.cars.length };
    } catch { /* A vehicle has no local sample on first selection. */ }
  }

  async record(payload: Record<string, unknown>, source: 'widget' | 'status') {
    await withLock('vehicle', () => persistVehicle(payload, source));
    this.services?.rescheduleVehicle(false);
  }

  async serve(req: IncomingMessage, res: ServerResponse, pathname: string) {
    if (!this.services || (pathname.startsWith('/data/') && !dataFiles.has(pathname))) {
      res.writeHead(404).end();
      return;
    }
    await this.services.handle(req, res);
  }

  stop() { this.services?.stop(); }
}
