import fs from "node:fs";
import { config as loadEnv } from "dotenv";

/** 立即把 config.env 重新载入 process.env（quick-auth 触发前同步调用）。 */
export function reloadEnvFile(envFile: string): void {
  try {
    loadEnv({ path: envFile, override: true });
  } catch {
    /* 文件正在替换或格式异常时忽略，下一轮再试 */
  }
}

/**
 * Rust daemon 写入 config.env 后，Node 侧车进程需要把新值重新载入 process.env
 * （换电 / 签到 / 福利 / 盯库存的定时任务都在 Node 里跑）。
 */
export function startEnvWatcher(envFile: string, intervalMs = 2000): { stop: () => void } {
  const signature = (): string => {
    try {
      const stat = fs.statSync(envFile);
      return `${stat.mtimeMs}:${stat.size}`;
    } catch {
      return "";
    }
  };
  let last = signature();
  const timer = setInterval(() => {
    const next = signature();
    if (next === last) return;
    last = next;
    if (!next) return;
    reloadEnvFile(envFile);
  }, intervalMs);
  timer.unref?.();
  return { stop: () => clearInterval(timer) };
}
