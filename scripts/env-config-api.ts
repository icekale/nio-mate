import type http from "node:http";
import { config as loadEnv } from "dotenv";
import {
  CHANGE_ENV_KEYS,
  getEnvFilePath,
  loadEnvSections,
  MAP_ENV_KEYS,
  saveEnvSection,
  TRAY_ENV_KEYS,
  VEHICLE_ENV_KEYS,
} from "./env-file.js";
import { isBodyTooLarge, readBodyLimited } from "./http-body.js";

function json(res: http.ServerResponse, status: number, body: unknown): void {
  res.writeHead(status, { "Content-Type": "application/json; charset=utf-8" });
  res.end(JSON.stringify(body));
}

/** 配置项都是短字符串，256 KB 足够容纳整段 URL 与 Body */
const MAX_CONFIG_BODY_BYTES = 256 * 1024;

function readBody(req: http.IncomingMessage): Promise<string> {
  return readBodyLimited(req, MAX_CONFIG_BODY_BYTES);
}

function reloadEnvFile(): void {
  loadEnv({ path: getEnvFilePath(), override: true });
}

const savedValue = "••••••••";

function publicConfig() {
  const sections = loadEnvSections();
  if (process.env.NIO_APP_MODE === "docker") {
    for (const section of Object.values(sections) as Record<string, string>[]) {
      for (const key of Object.keys(section)) {
        if (section[key] && /_(TOKEN|URL|KEY|CODE|BODY|MOBILEINFO|WEBHOOK|BLACKBOX)$/.test(key)) section[key] = savedValue;
      }
    }
  }
  return sections;
}

function pickSectionUpdates(
  keys: readonly string[],
  body: Record<string, string>,
): Record<string, string> {
  const updates: Record<string, string> = {};
  for (const key of keys) {
    if (typeof body[key] === "string" && body[key] !== savedValue) {
      updates[key] = body[key] ?? "";
    }
  }
  return updates;
}

export async function handleConfigRequest(
  req: http.IncomingMessage,
  res: http.ServerResponse,
  pathname: string,
  method: string,
): Promise<boolean> {
  if (pathname === "/config" && method === "GET") {
    try {
      json(res, 200, { ok: true, path: getEnvFilePath(), ...publicConfig() });
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      json(res, 500, { ok: false, error: message });
    }
    return true;
  }

  if (
    (pathname === "/config/vehicle" ||
      pathname === "/config/change" ||
      pathname === "/config/tray" ||
      pathname === "/config/map") &&
    method === "PUT"
  ) {
    try {
      const raw = await readBody(req);
      const body = JSON.parse(raw) as Record<string, string>;
      const keys =
        pathname === "/config/vehicle"
          ? VEHICLE_ENV_KEYS
          : pathname === "/config/change"
            ? CHANGE_ENV_KEYS
            : pathname === "/config/map"
              ? MAP_ENV_KEYS
              : TRAY_ENV_KEYS;
      const updates = pickSectionUpdates(keys, body);
      if (Object.keys(updates).length === 0 && keys.some(key => body[key] === savedValue)) {
        json(res, 200, { ok: true, updated: [] });
        return true;
      }
      if (Object.keys(updates).length === 0) {
        json(res, 400, { ok: false, error: "没有可更新的字段" });
        return true;
      }
      saveEnvSection(updates);
      reloadEnvFile();
      json(res, 200, { ok: true, updated: Object.keys(updates) });
    } catch (err) {
      if (isBodyTooLarge(err)) {
        json(res, 413, { ok: false, error: "请求体过大" });
        return true;
      }
      const message = err instanceof Error ? err.message : String(err);
      json(res, 500, { ok: false, error: message });
    }
    return true;
  }

  return false;
}
