import fs from "node:fs";
import path from "node:path";

/** 未登录时使用的 profile，与 SQLite / API 侧的 local 作用域一致 */
export const LOCAL_PROFILE = "local";
/** 已登录但尚未选定车辆时使用的 vehicleId，与 SQLite / API 侧的 default 作用域一致 */
export const DEFAULT_VEHICLE = "default";
/** 旧版无 vehicleId 会话的目录名，仅作为兼容读取 / 写入的回退位置 */
export const LEGACY_VEHICLE_DIR = "account";

export interface ScopeLogin {
  profile?: string | null;
  vehicleId?: string | null;
}

export interface CanonicalScope {
  profile: string;
  vehicleId: string;
}

/** 把任意登录态归一到 canonical 作用域键；缺省或空字符串回落到 local / default */
export function canonicalScope(login?: ScopeLogin | null): CanonicalScope {
  return {
    profile: login?.profile || LOCAL_PROFILE,
    vehicleId: login?.vehicleId || DEFAULT_VEHICLE,
  };
}

/** canonical vehicleId 对应的目录名 */
export function vehicleDirName(vehicleId?: string | null): string {
  return vehicleId || DEFAULT_VEHICLE;
}

/**
 * 解析当前会话的数据目录。
 * - 无会话：保持 baseDataDir 不变（手动配置 / CLI 模式）
 * - 有 vehicleId：<base 父目录>/profiles/<profile>/<vehicleId>
 * - 无 vehicleId：canonical 为 profiles/<profile>/default；若 canonical 目录不存在且旧版
 *   profiles/<profile>/account 存在，则沿用旧目录读写，不自动改名
 */
export function resolveVehicleDataDir(
  baseDataDir: string,
  login?: ScopeLogin | null,
): string {
  if (!login) return baseDataDir;
  const scope = canonicalScope(login);
  const profileDir = path.join(path.dirname(baseDataDir), "profiles", scope.profile);
  if (login.vehicleId) return path.join(profileDir, vehicleDirName(login.vehicleId));
  const canonical = path.join(profileDir, vehicleDirName(null));
  const legacy = path.join(profileDir, LEGACY_VEHICLE_DIR);
  if (!fs.existsSync(canonical) && fs.existsSync(legacy)) return legacy;
  return canonical;
}
