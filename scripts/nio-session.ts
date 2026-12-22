import { createHash, randomUUID } from "node:crypto";
import { NioAuthError } from "../src/lib/nio-api-errors.js";
import type { AccountStatus, NioCar } from "../src/lib/nio-account.js";

export interface WebLogin {
  token: string;
  expiresAt: number | null;
  userId: string;
  partition?: 0 | 1;
}

export interface SavedLogin extends WebLogin {
  deviceId: string;
  profile: string;
  cars: NioCar[];
  vehicleId: string | null;
  lastRenewedAt: number | null;
}

function epochMs(value: unknown): number | null {
  const n = Number(value);
  if (!Number.isFinite(n) || n <= 0) return null;
  return n < 1e11 ? n * 1000 : n;
}

/** 仅解析官网自己写入本应用登录窗口的账号 Cookie。 */
export function parseWebLogin(value: string, cookieExpiry?: number): WebLogin | null {
  try {
    const info = JSON.parse(decodeURIComponent(value)) as Record<string, unknown>;
    const token = info.access_token ?? info.accessToken ?? info.token;
    if (typeof token !== "string" || !/^[\w.~+/-]{16,8192}={0,2}$/.test(token)) return null;
    let expiresAt = epochMs(info.expires_at ?? info.expire_time ?? info.expiresAt);
    const parts = token.split(".");
    if (parts.length === 3) {
      try {
        // JWT exp 仅用于安排续期，登录是否有效由蔚来服务端决定。
        expiresAt = epochMs(JSON.parse(Buffer.from(parts[1], "base64url").toString()).exp) ?? expiresAt;
      } catch { /* 不透明 Token */ }
    }
    const end = epochMs(cookieExpiry);
    if (end && (!expiresAt || end < expiresAt)) expiresAt = end;
    return { token, expiresAt, userId: String(info.user_id ?? info.userId ?? info.account_id ?? "") };
  } catch {
    return null;
  }
}

const LEAD_MS = 10 * 60_000;
const CHECK_MS = 6 * 3600_000;
const BACKOFF_MS = 5 * 60_000;

export class NioSession {
  private current: SavedLogin | null = null;
  private pending: Promise<boolean> | null = null;
  private retryAfter = 0;
  private nextCheck = 0;
  private rejected = false;
  private message = "";
  vehicleError = "";

  constructor(
    private readonly renew: (prior: WebLogin) => Promise<WebLogin | null>,
    private readonly save: (login: SavedLogin | null) => void,
  ) {}

  get login() { return this.current; }

  status(): AccountStatus {
    const login = this.current;
    return {
      loggedIn: Boolean(login),
      expiresAt: login?.expiresAt ?? null,
      lastRenewedAt: login?.lastRenewedAt ?? null,
      message: this.message,
      cars: login?.cars ?? [],
      vehicleId: login?.vehicleId ?? null,
      vehicleError: this.vehicleError,
    };
  }

  restore(login: SavedLogin | null) {
    this.current = login;
    this.nextCheck = login?.expiresAt ? login.expiresAt - LEAD_MS : Date.now() + CHECK_MS;
    this.retryAfter = 0;
    this.rejected = false;
    this.message = "";
    this.vehicleError = "";
  }

  commit(login: SavedLogin | null) {
    this.save(login);
    this.restore(login);
  }

  connect(login: WebLogin) {
    const same = login.userId ? login.userId === this.current?.userId : login.token === this.current?.token;
    const profile = login.userId ? createHash("sha256").update(login.userId).digest("hex").slice(0, 24) : randomUUID();
    const next: SavedLogin = {
      deviceId: randomUUID().replaceAll("-", ""),
      profile,
      cars: [],
      vehicleId: null,
      lastRenewedAt: null,
      ...(same ? this.current : null),
      ...login,
    };
    this.commit(next);
  }

  disconnect() {
    this.commit(null);
  }

  get renewing() { return this.pending; }

  setCars(cars: NioCar[], selected?: string) {
    if (!this.current) throw new NioAuthError("请先登录蔚来账号");
    const wanted = selected ?? this.current.vehicleId;
    const vehicleId = cars.find(car => car.id === wanted)?.id ?? (cars.length === 1 ? cars[0].id : null);
    const next = { ...this.current, cars, vehicleId };
    this.save(next);
    this.current = next;
    this.vehicleError = cars.length ? "" : "账号下未找到可用车辆";
  }

  async refresh(force = false): Promise<boolean> {
    const prior = this.current;
    if (!prior) return false;
    if (this.pending) return this.pending;
    if (!force && (Date.now() < this.retryAfter || (!this.rejected && Date.now() < this.nextCheck))) return false;
    this.retryAfter = Date.now() + BACKOFF_MS;
    this.pending = this.renew(prior).then(login => {
      if (prior.token !== this.current?.token || prior.profile !== this.current.profile) return false;
      if (login && prior.userId && login.userId !== prior.userId) {
        this.message = "官网账号已切换，请重新登录";
        return false;
      }
      const rotated = login && login.token !== prior.token;
      const extended = login && prior.expiresAt && (login.expiresAt ?? 0) > prior.expiresAt;
      if (!login || (!rotated && (!extended || this.rejected)) || (login.expiresAt && login.expiresAt <= Date.now())) {
        const expired = this.rejected || (prior.expiresAt && prior.expiresAt <= Date.now());
        this.message = expired || !login ? "官网会话需要重新登录" : "官网暂未签发新凭据";
        this.nextCheck = prior.expiresAt && !expired ? Math.min(prior.expiresAt, Date.now() + CHECK_MS) : Date.now() + CHECK_MS;
        if (expired || !login) this.retryAfter = this.nextCheck;
        return false;
      }
      const next = { ...this.current, ...login, userId: login.userId || prior.userId, lastRenewedAt: Date.now() };
      this.save(next);
      this.current = next;
      this.message = "";
      this.rejected = false;
      this.nextCheck = next.expiresAt ? next.expiresAt - LEAD_MS : Date.now() + CHECK_MS;
      return true;
    }).catch(() => {
      if (prior.token === this.current?.token) this.message = "官网续期暂时失败，稍后自动重试";
      return false;
    }).finally(() => { this.pending = null; });
    return this.pending;
  }

  async request<T>(send: (login: SavedLogin) => Promise<T>): Promise<T> {
    const profile = this.current?.profile;
    await this.refresh();
    const login = this.current;
    if (!login || profile !== login.profile) throw new NioAuthError("请先登录蔚来账号");
    try {
      return await send(login);
    } catch (error) {
      if (!(error instanceof NioAuthError) || this.current?.profile !== profile) throw error;
      if (login.token === this.current.token) {
        this.rejected = true;
        await this.refresh();
        if (this.current?.token === login.token && !this.message) this.message = "当前授权被拒绝，请检查账号权限或重新登录";
      }
      if (this.current?.profile === profile && this.current.token !== login.token) {
        try {
          return await send(this.current);
        } catch (retryError) {
          if (!(retryError instanceof NioAuthError)) throw retryError;
          this.message = "新授权仍被拒绝，请检查账号权限或重新登录";
        }
      }
      throw new NioAuthError("蔚来拒绝了本次授权，请在「蔚来账号」重新登录或检查接口权限");
    }
  }
}

let desktop: NioSession | null = null;
export function setDesktopSession(value: NioSession | null) { desktop = value; }
export function activeSession() { return desktop?.login ? desktop : null; }
