import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";

/**
 * 本地会话加密：使用用户数据目录中的 32 字节随机密钥做 AES-256-GCM 加密。
 * 不依赖系统钥匙串，重新打包或签名变化都不会触发授权弹窗。
 */
export interface LocalEnvelope {
  v: 2;
  alg: "aes-256-gcm";
  iv: string;
  tag: string;
  data: string;
}

export const SESSION_KEY_FILE = "session.key";

export function loadOrCreateLocalKey(userData: string): Buffer {
  const file = path.join(userData, SESSION_KEY_FILE);
  try {
    const existing = Buffer.from(fs.readFileSync(file, "utf8").trim(), "base64");
    if (existing.length === 32) {
      try { fs.chmodSync(file, 0o600); } catch { /* 权限收紧失败不影响加密 */ }
      return existing;
    }
  } catch { /* 首次运行或文件损坏，重新生成 */ }

  const key = crypto.randomBytes(32);
  fs.mkdirSync(userData, { recursive: true });
  fs.writeFileSync(file, key.toString("base64"), { mode: 0o600 });
  try { fs.chmodSync(file, 0o600); } catch { /* ignore */ }
  return key;
}

export function encryptLocal(plain: string, key: Buffer): string {
  if (key.length !== 32) throw new Error("本地密钥长度无效");
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
  const data = Buffer.concat([cipher.update(plain, "utf8"), cipher.final()]);
  const envelope: LocalEnvelope = {
    v: 2,
    alg: "aes-256-gcm",
    iv: iv.toString("base64"),
    tag: cipher.getAuthTag().toString("base64"),
    data: data.toString("base64"),
  };
  return JSON.stringify(envelope);
}

export function decryptLocal(payload: string, key: Buffer): string | null {
  try {
    const envelope = JSON.parse(payload) as Partial<LocalEnvelope>;
    if (envelope.v !== 2 || envelope.alg !== "aes-256-gcm") return null;
    if (typeof envelope.iv !== "string" || typeof envelope.tag !== "string" || typeof envelope.data !== "string") return null;
    const decipher = crypto.createDecipheriv("aes-256-gcm", key, Buffer.from(envelope.iv, "base64"));
    decipher.setAuthTag(Buffer.from(envelope.tag, "base64"));
    const plain = Buffer.concat([decipher.update(Buffer.from(envelope.data, "base64")), decipher.final()]);
    return plain.toString("utf8");
  } catch {
    return null;
  }
}

/** 是否为旧版 safeStorage/钥匙串密文（不是本地加密信封） */
export function isLegacySessionPayload(payload: string): boolean {
  try {
    const parsed = JSON.parse(payload) as Partial<LocalEnvelope>;
    return !(parsed && parsed.v === 2 && parsed.alg === "aes-256-gcm");
  } catch {
    return true;
  }
}
