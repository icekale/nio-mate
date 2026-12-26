// 浏览器助手读取官网登录 Cookie；与 crates/nio-auth 的 parse_web_login 使用同一组测试向量。

export interface WebLogin {
  token: string;
  expiresAt: number | null;
  userId: string;
  partition?: 0 | 1;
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
