/**
 * 影子回放预加载（D13）：固定时钟 + 确定性 UUID。
 *
 * 必须在导入任何领域模块之前通过 `--import` 加载：
 *   node --import tsx --import ./scripts/shadow-preload.ts ...
 *
 * 覆盖项（只覆盖以下两处，其它时间 / 随机来源不做替换）：
 * 1. `Date.now()` 固定返回 `NIO_SHADOW_NOW`（整数 epoch 毫秒）。回放路径中
 *    `new Date()` 无参调用不存在；`new Date(ts)` / 带参构造保持原样。
 * 2. `node:crypto` 的 `randomUUID` 替换为单调计数器生成的 RFC 4122 形状 UUID：
 *    `00000000-0000-4000-8000-<12 位十进制计数>`（从 000000000001 开始）。
 *    原因：scripts/energy-log.ts#createGeofence 使用 `geo-${randomUUID()}` 生成围栏 id。
 *    通过 `module.syncBuiltinESMExports()` 把补丁同步到 ESM 命名导出，
 *    使 `import { randomUUID } from "node:crypto"` 拿到确定性实现。
 *
 * 同时设置 `NIO_SHADOW_PRELOAD=1`，供 shadow-run / shadow-compare 校验预加载已生效。
 */
import crypto from "node:crypto";
import { syncBuiltinESMExports } from "node:module";

const rawNow = process.env.NIO_SHADOW_NOW?.trim();
if (!rawNow || !/^\d+$/.test(rawNow)) {
  throw new Error("shadow-preload: NIO_SHADOW_NOW 必须是正整数毫秒时间戳");
}
const fixedNow = Number(rawNow);
if (!Number.isSafeInteger(fixedNow) || fixedNow <= 0) {
  throw new Error("shadow-preload: NIO_SHADOW_NOW 超出安全整数范围或不是正数");
}

Date.now = () => fixedNow;

let uuidCounter = 0;
crypto.randomUUID = (() => {
  uuidCounter += 1;
  return `00000000-0000-4000-8000-${String(uuidCounter).padStart(12, "0")}`;
}) as typeof crypto.randomUUID;
syncBuiltinESMExports();

process.env.NIO_SHADOW_PRELOAD = "1";

export const SHADOW_FIXED_NOW = fixedNow;
export const SHADOW_UUID_PREFIX = "00000000-0000-4000-8000-";
